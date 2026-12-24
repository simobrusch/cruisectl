use super::*;
use crate::domain::work::{LimitKind, Spent, Yield};

#[test]
fn a_clean_result_is_done() {
    let end = end(BUILD, 0);

    assert_eq!(end.end, StepEnd::Done(Yield::Nothing));
    assert_eq!(end.words, "The total now has the discount.");
    assert_eq!(end.answer, None);
    let refused = ["Edit: /work/shop/.husky/pre-push", "Bash: git push --force"];
    assert_eq!(end.refused, refused);
    let spent = Spent {
        // As measured, not the 83 that the program says.
        seconds: 95,
        turns: Some(4),
        tokens: Some(2440),
        micro_dollars: Some(153_400),
        is_price_complete: true,
    };
    assert_eq!(end.spent, spent);
    assert_eq!(end.conversation_micro_dollars, Some(153_400));
}

#[test]
fn a_reader_gives_its_answer() {
    let (_, end) = read(&reader(), PLAN.as_bytes(), Some(0));

    assert_eq!(end.end, StepEnd::Done(Yield::Nothing));
    let answer = json!({"steps": ["Add the discount"], "cannot": null});
    assert_eq!(end.answer, Some(answer));
}

#[test]
fn an_answer_without_a_success_is_dropped() {
    let output = with(PLAN, "result", |result| result["is_error"] = json!(true));

    let (_, end) = read(&reader(), output.as_bytes(), Some(0));

    failure(&end);
    assert_eq!(end.answer, None);
}

#[test]
fn a_missing_answer_is_a_failure() {
    let without = with(PLAN, "result", |result| {
        let fields = result.as_object_mut().expect("fields");
        fields.remove("structured_output");
    });
    let empty = with(PLAN, "result", |result| {
        result["structured_output"] = json!(null);
    });
    for output in [without, empty] {
        let (_, end) = read(&reader(), output.as_bytes(), Some(0));

        assert!(failure(&end).0);
        assert_eq!(end.answer, None);
    }
}

#[test]
fn success_with_an_error_is_no_success() {
    let (again, why) = (true, "Claude Code stopped with an error");
    let ended = end(&result(&json!({"is_error": true})), 0);
    assert_eq!(failure(&ended), (again, why));

    // Neither is a result that doesn't say it clearly.
    for value in [json!(null), json!("false"), json!(0)] {
        failure(&end(&result(&json!({"is_error": value})), 0));
    }
}

#[test]
fn a_success_needs_all_its_marks() {
    let cases = [
        json!({"subtype": "partial_success"}),
        json!({"subtype": null}),
        json!({"terminal_reason": "aborted_tools"}),
        json!({"terminal_reason": 5}),
        json!({"stop_reason": "max_tokens"}),
        json!({"stop_reason": "refusal"}),
        json!({"stop_reason": "declined"}),
        json!({"stop_reason": 7}),
        // Only an answer in a shape may end with a tool.
        json!({"stop_reason": "tool_use"}),
        json!({"stop_reason": "tool_use", "structured_output": {"a": 1}}),
        json!({"num_turns": 0}),
        json!({"num_turns": null}),
        json!({"num_turns": "4"}),
    ];
    for fields in cases {
        failure(&end(&result(&fields), 0));
    }
    for code in [Some(1), Some(143), None] {
        let (_, end) = read(&job(), BUILD.as_bytes(), code);
        assert!(failure(&end).0, "{code:?}");
    }
    for stop in [json!(null), json!("stop_sequence")] {
        let fine = result(&json!({"stop_reason": stop}));
        assert!(matches!(end(&fine, 0).end, StepEnd::Done(_)), "{stop}");
    }
    // Older versions don't have this field.
    let older = result(&json!({"terminal_reason": null}));
    assert!(matches!(end(&older, 0).end, StepEnd::Done(_)));
}

#[test]
fn a_success_without_a_start_is_a_failure() {
    let (_, output) = BUILD.split_once('\n').expect("lines");

    failure(&end(output, 0));
}

#[test]
fn a_missing_result_is_a_failure() {
    let crash = include_str!("lines/crash.jsonl");
    for (output, code) in [
        (crash, 1),
        (crash, 0),
        ("", 0),
        ("Error: unknown option", 1),
    ] {
        let end = end(output, code);

        assert!(failure(&end).0, "{output}");
        assert_eq!((end.spent.turns, end.spent.tokens), (None, None));
        assert_eq!(end.spent.micro_dollars, None);
        assert_eq!(end.spent.seconds, 95);
        assert!(!end.spent.is_price_complete);
    }
    assert_eq!(end(crash, 1).words, "I'll look at the total first.");
}

#[test]
fn the_last_result_counts() {
    let failed = result(&json!({"is_error": true}));

    failure(&end(&format!("{BUILD}{failed}"), 0));
    let output = format!("{failed}{BUILD}");
    assert!(matches!(end(&output, 0).end, StepEnd::Done(_)));
}

#[test]
fn what_follows_a_result_must_be_clear() {
    // The second result can't be read, or never comes.
    let more = include_str!("lines/crash.jsonl");
    let half = &BUILD[..BUILD.len() - 20];
    for rest in [more, half, "{\"type\":\"result\"", "oops"] {
        assert!(failure(&end(&format!("{BUILD}{rest}"), 0)).0, "{rest}");
    }
}

#[test]
fn turns_only_count_if_the_agent_has_answered() {
    // The work goes on with a conversation that had a turn, so it has to exist.
    assert_eq!(end(BUILD, 0).spent.turns, Some(4));
    let expired = include_str!("lines/login_expired.jsonl");
    assert_eq!(end(expired, 1).spent.turns, None);

    let failed = result(&json!({
        "subtype": "error_during_execution", "is_error": true, "num_turns": 1,
        "startup_failure_reason": "proxy_invalid",
    }));
    let lines: Vec<&str> = failed.lines().collect();
    let only_ends = [lines[0], lines[lines.len() - 1]].join("\n");
    assert_eq!(end(&only_ends, 1).spent.turns, None);
}

#[test]
fn the_tokens_of_all_results_count() {
    let second = result(&json!({"total_cost_usd": 0.2, "num_turns": 2}));

    let spent = end(&format!("{BUILD}{second}"), 0).spent;

    assert_eq!(spent.tokens, Some(4880));
    // This one is a total already.
    assert_eq!(spent.micro_dollars, Some(200_000));

    // What was known stays known.
    let unknown = result(&json!({"usage": null}));
    assert_eq!(
        end(&format!("{BUILD}{unknown}"), 0).spent.tokens,
        Some(2440)
    );
}

#[test]
fn our_limits_are_named() {
    let turns = end(include_str!("lines/max_turns.jsonl"), 1);
    assert_eq!(turns.end, StepEnd::Limit(LimitKind::Turns));
    assert_eq!(turns.words, "Reached maximum number of turns (4)");

    let price = json!({"subtype": "error_max_budget_usd", "is_error": true});
    let price = end(&result(&price), 1);
    assert_eq!(price.end, StepEnd::Limit(LimitKind::Price));
}

#[test]
fn a_run_that_could_not_start_isnt_repeated() {
    let output = result(&json!({
        "subtype": "error_during_execution",
        "is_error": true,
        "startup_failure_reason": "config_file_invalid",
        "result": null,
        "errors": ["Not valid JSON", 3, "Repair it"],
    }));

    let end = end(&output, 1);

    assert!(!failure(&end).0);
    assert_eq!(end.words, "Not valid JSON\n\nRepair it");
}

#[test]
fn what_is_unknown_isnt_zero() {
    let odd = [json!(null), json!("1"), json!(-1), json!(-0.5)];
    for value in odd {
        let spent = end(
            &result(&json!({
                "num_turns": value, "total_cost_usd": value, "usage": value,
            })),
            0,
        );
        let spent = spent.spent;
        assert_eq!((spent.turns, spent.tokens), (None, None), "{value}");
        assert_eq!(spent.micro_dollars, None, "{value}");
        assert!(!spent.is_price_complete);
    }

    // After a crash, all of it can be zero.
    let crashed = json!({
        "subtype": "error_during_execution", "is_error": true, "total_cost_usd": 0,
        "num_turns": 0, "usage": {"input_tokens": 0, "output_tokens": 0},
    });
    let spent = end(&result(&crashed), 1).spent;
    let known = (spent.turns, spent.tokens, spent.micro_dollars);
    assert_eq!(known, (None, None, None));
    assert!(!spent.is_price_complete);
}

#[test]
fn refusals_are_known_without_a_result() {
    let lines: Vec<_> = BUILD.lines().collect();
    let output = lines[..lines.len() - 1].join("\n");

    assert_eq!(end(&output, 1).refused, ["Edit"]);
}
