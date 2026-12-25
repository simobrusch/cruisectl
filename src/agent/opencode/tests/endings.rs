use super::*;
use crate::domain::work::{LimitKind, Spent, Yield};

#[test]
fn a_clean_result_is_done() {
    let end = end(BUILD, 0);

    assert_eq!(end.end, StepEnd::Done(Yield::Nothing));
    assert_eq!(end.words, "The total now has the discount.");
    assert_eq!(end.answer, None);
    assert_eq!(end.refused, ["read: /agents/opencode/key"]);
    let spent = Spent {
        seconds: 95,
        turns: Some(3),
        tokens: Some(2000),
        micro_dollars: Some(25_000),
        is_price_complete: true,
    };
    assert_eq!(end.spent, spent);
    assert_eq!(end.price_of, PriceOf::Step);
}

#[test]
fn a_reader_gives_its_answer() {
    let (_, end) = read(&reader(), PLAN.as_bytes(), Some(0));

    assert_eq!(end.end, StepEnd::Done(Yield::Nothing));
    let answer = json!({"steps": ["Add the discount"], "cannot": null});
    assert_eq!(end.answer, Some(answer));
}

/// Neither one in another form counts, nor one before the end.
#[test]
fn a_missing_answer_is_a_failure() {
    for text in ["I am done.", "{\"steps\": 1, \"cannot\": null}"] {
        let output = with(PLAN, "text", |event| event["part"]["text"] = json!(text));
        let (_, end) = read(&reader(), output.as_bytes(), Some(0));

        assert!(failure(&end).0);
        assert_eq!(end.answer, None);
    }
}

#[test]
fn success_with_an_error_is_no_success() {
    let error = json!({"type": "error", "error": {"type": "unknown", "message": "Broken"}});
    let output = format!("{PLAN}{error}\n");

    let (_, end) = read(&reader(), output.as_bytes(), Some(0));

    assert_eq!(failure(&end), (true, "OpenCode stopped with an error"));
    assert_eq!((end.answer, &*end.words), (None, "Broken"));
}

#[test]
fn a_missing_result_is_a_failure() {
    let (cut, _) = BUILD.trim_end().rsplit_once('\n').expect("lines");
    for output in [cut, "", "Error: unknown option", "{\"type\":\"new\"}"] {
        for code in [Some(0), Some(1), None] {
            let (_, end) = read(&writer(), output.as_bytes(), code);
            assert!(failure(&end).0, "{output}");
        }
    }
    let nothing = end("", 0);
    assert_eq!((nothing.spent.turns, nothing.spent.tokens), (None, None));
}

#[test]
fn the_last_result_counts() {
    let finished = |reason: Value| {
        let output = with(BUILD, "step_finish", |event| {
            event["part"]["reason"] = reason.clone();
        });
        end(&output, 0)
    };
    for reason in ["tool-calls", "length", "error", "unknown", "new"] {
        assert!(failure(&finished(json!(reason))).0, "{reason}");
    }
    assert!(failure(&finished(json!(null))).0);
    assert!(!failure(&finished(json!("content-filter"))).0);

    // The agent was done, but then it went on.
    let again = r#"{"type":"step_start","part":{"messageID":"msg_9"}}"#;
    assert!(failure(&end(&format!("{BUILD}{again}\n"), 0)).0);
    for code in [Some(1), Some(143), None] {
        let (_, end) = read(&writer(), BUILD.as_bytes(), code);
        assert!(failure(&end).0, "{code:?}");
    }
}

#[test]
fn an_end_without_any_work_is_a_failure() {
    let lines: Vec<_> = BUILD.lines().rev().take(3).collect();
    let output = format!("{}\n{}\n", lines[2], lines[0]);

    let end = end(&output, 0);

    assert_eq!(failure(&end).1, "OpenCode ended without doing anything");
}

#[test]
fn an_expired_login_is_a_login() {
    let end = end(&error("provider.auth", "invalid x-api-key"), 1);

    assert_eq!(end.end, StepEnd::Login("opencode auth login".into()));
    assert_eq!(end.words, "invalid x-api-key");
}

#[test]
fn an_unknown_limit_asks() {
    for kind in [
        "provider.quota",
        "provider.rate-limit",
        "provider.budget-limit",
        "provider.go-limit",
        "provider.free-limit",
    ] {
        let output = error(kind, "You have no credits left");
        let (signs, end) = read(&writer(), output.as_bytes(), Some(1));

        assert!(signs.contains(&Sign::Limit { until: None }));
        assert_eq!(end.end, StepEnd::UsageLimit { until: None }, "{kind}");
    }
}

#[test]
fn a_rejected_limit_names_its_time() {
    let after = |wait: Value| {
        let output = with(&error("provider.quota", "Later"), "error", |event| {
            event["error"]["retryAfterMs"] = wait.clone();
        });
        end(&output, 1).end
    };

    let until = Timestamp::from_second(1_798_033_600).ok();
    assert_eq!(after(json!(3_600_000)), StepEnd::UsageLimit { until });
    // None of these can be the end of a limit.
    for wait in [
        json!(-5),
        json!(0),
        json!("soon"),
        json!(9_000_000_000_i64),
        json!(u64::MAX),
    ] {
        let unknown = StepEnd::UsageLimit { until: None };
        assert_eq!(after(wait), unknown);
    }
}

#[test]
fn an_error_says_whether_to_try_again() {
    for (kind, message, again) in [
        ("provider.internal", "Overloaded", true),
        ("provider.transport", "Can't reach it", true),
        ("provider.timeout", "", true),
        ("aborted", "Session interrupted", true),
        ("a.new.one", "", true),
        ("provider.invalid-request", "Bad", false),
        ("provider.content-filter", "No", false),
        ("provider.no-route", "No", false),
        ("provider.go-access", "No", false),
        ("unknown", "Model not found: anthropic/none", false),
        ("unknown", "Model unavailable: anthropic/none", false),
    ] {
        let end = end(&error(kind, message), 1);
        assert_eq!(failure(&end).0, again, "{kind}: {message}");
        assert_eq!(end.words, message);
    }
}

#[test]
fn an_error_cannot_control_the_terminal() {
    let end = end(&error("unknown", "Bad \u{1b}[31m\u{202e}"), 1);

    assert_eq!(end.words, "Bad [31m");
}

/// The program is stopped then, so there is no code.
#[test]
fn too_many_turns_are_a_limit() {
    let mut job = writer();
    job.limits.turns = 2;
    let lines: Vec<_> = BUILD.lines().take(10).collect();

    let (signs, end) = read(&job, lines.join("\n").as_bytes(), None);

    assert_eq!(signs.last(), Some(&Sign::Over));
    assert_eq!(end.end, StepEnd::Limit(LimitKind::Turns));
    assert_eq!(end.spent.turns, Some(2));

    job.limits.turns = 3;
    let (signs, end) = read(&job, BUILD.as_bytes(), Some(0));
    assert!(!signs.contains(&Sign::Over));
    assert!(matches!(end.end, StepEnd::Done(_)));
}

#[test]
fn a_price_that_is_too_high_is_a_limit() {
    let mut job = writer();
    job.limits.dollars = Some(0.02);
    let (signs, end) = read(&job, BUILD.as_bytes(), None);
    assert!(signs.contains(&Sign::Over));
    assert_eq!(end.end, StepEnd::Limit(LimitKind::Price));

    // It was done with the turn that reached it.
    job.limits.dollars = Some(0.024);
    let (signs, end) = read(&job, BUILD.as_bytes(), Some(0));
    assert!(!signs.contains(&Sign::Over));
    assert!(matches!(end.end, StepEnd::Done(_)));

    for nothing in [0.0, -1.0, f64::NAN] {
        job.limits.dollars = Some(nothing);
        let (signs, _) = read(&job, BUILD.as_bytes(), None);
        assert!(signs.contains(&Sign::Over), "{nothing}");
    }
}

#[test]
fn an_unknown_price_is_never_guessed() {
    let costs = |cost: Value| {
        let last = with(BUILD, "step_finish", |event| {
            event["part"]["cost"] = cost.clone();
        });
        let end = end(&last, 0);
        (end.spent.micro_dollars, end.spent.is_price_complete)
    };
    // It says zero if it doesn't know the price.
    for cost in [json!(0), json!(null), json!(-1), json!("1")] {
        assert_eq!(costs(cost.clone()), (Some(22_500), false), "{cost}");
    }
    let all = BUILD.replace("\"cost\":0.0", "\"cost\":0,\"was\":0.0");
    let end = end(&all, 0);
    let price = (end.spent.micro_dollars, end.spent.is_price_complete);
    assert_eq!(price, (None, false));

    // Nobody knows what the turn that was cut off has cost.
    let lines: Vec<_> = BUILD.lines().take(10).collect();
    let (_, cut) = read(&writer(), lines.join("\n").as_bytes(), None);
    let price = (cut.spent.micro_dollars, cut.spent.is_price_complete);
    assert_eq!(price, (Some(22_500), false));
}
