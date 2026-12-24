//! Logins, limits and other troubles with the provider.

use super::*;

const RESET: Timestamp = Timestamp::constant(1_798_038_000, 0);

#[test]
fn a_rejected_limit_names_its_time() {
    let output = include_str!("lines/session_limit.jsonl");
    let until = |output: &str| match end(output, 1).end {
        StepEnd::UsageLimit { until } => until,
        other => panic!("{other:?}"),
    };
    assert_eq!(until(output), Some(RESET));

    let odd = [json!(null), json!("3:45pm"), json!(1e300), json!(-1e300)];
    for value in odd {
        let output = with(output, "rate_limit_event", |event| {
            event["rate_limit_info"]["resetsAt"] = value.clone();
        });
        assert_eq!(until(&output), None, "{value}");
    }
    // Waiting doesn't help if somebody has to pay first.
    let output = with(output, "rate_limit_event", |event| {
        event["rate_limit_info"]["errorCode"] = json!("credits_required");
    });
    assert_eq!(until(&output), None);
}

#[test]
fn a_limit_is_seen_without_its_event() {
    let cases = [
        (
            "rate_limit",
            "You've hit your weekly limit · resets Mon 12:00am",
        ),
        ("rate_limit", "You’ve hit your team's shared budget"),
        ("billing_error", "Credit balance is too low"),
        (
            "rate_limit",
            "This request exceeds your group's budget. Ask your admins to raise it.",
        ),
        ("rate_limit", "Usage credits required for 1M context"),
    ];
    for (kind, text) in cases {
        let end = failed_with(kind, text);
        assert_eq!(end.end, StepEnd::UsageLimit { until: None }, "{text}");
        assert_eq!(end.words, text);
    }
    // The servers are busy, which is no limit of ours.
    let busy = "API Error: Server is temporarily limiting requests (not your usage limit)";
    assert!(failure(&failed_with("rate_limit", busy)).0);
}

/// A run in which the program says that a request failed.
fn failed_with(kind: &str, text: &str) -> AgentEnd {
    let output = with(BUILD, "assistant", |event| event["error"] = json!(kind));
    let output = with(&output, "result", |result| {
        result["is_error"] = json!(true);
        result["result"] = json!(text);
    });
    end(&output, 1)
}

#[test]
fn a_limit_that_is_over_doesnt_count() {
    let output = include_str!("lines/session_limit.jsonl");
    let end = end(&format!("{output}{BUILD}"), 0);

    assert!(matches!(end.end, StepEnd::Done(_)));
}

#[test]
fn an_expired_login_is_a_login() {
    let output = include_str!("lines/login_expired.jsonl");
    let login = StepEnd::Login("claude auth login".into());

    assert_eq!(end(output, 1).end, login);
    // Even if the exit code says otherwise, or the kind is missing.
    assert_eq!(end(output, 0).end, login);
    let output = with(output, "assistant", |event| event["error"] = json!(null));
    let output = with(&output, "result", |event| {
        event["api_error_status"] = json!(null);
    });
    assert_eq!(end(&output, 1).end, login);
    // The agent's own words are no login.
    let words = result(&json!({"result": "Not logged in · Please run /login"}));
    assert!(matches!(end(&words, 0).end, StepEnd::Done(_)));
}

#[test]
fn another_try_only_follows_if_it_may_help() {
    for (kind, again) in [
        ("server_error", true),
        ("overloaded", true),
        ("max_output_tokens", true),
        ("unknown", true),
        ("brand_new", true),
        ("model_not_found", false),
        ("invalid_request", false),
        ("account_on_hold", false),
        ("oauth_org_not_allowed", false),
    ] {
        assert_eq!(failure(&failed_with(kind, "")).0, again, "{kind}");
    }
}

/// A run that stopped in the middle, after these events.
fn cut_after(events: &[Value]) -> AgentEnd {
    let (start, _) = BUILD.split_once('\n').expect("lines");
    let events: String = events.iter().map(|event| format!("{event}\n")).collect();
    end(&format!("{start}\n{events}"), 1)
}

fn rejected() -> Value {
    json!({
        "type": "rate_limit_event",
        "rate_limit_info": {"status": "rejected", "resetsAt": 1_798_038_000},
    })
}

fn said(text: &str, error: Option<&str>) -> Value {
    json!({
        "type": "assistant", "error": error,
        "message": {"content": [{"type": "text", "text": text}]},
    })
}

#[test]
fn a_limit_or_login_explains_a_missing_result() {
    let limit = StepEnd::UsageLimit { until: Some(RESET) };
    let login = StepEnd::Login("claude auth login".into());
    let hit = said("You've hit your weekly limit", Some("rate_limit"));
    let expired = said("Failed to authenticate", Some("authentication_failed"));

    assert_eq!(cut_after(&[rejected()]).end, limit);
    assert_eq!(cut_after(&[rejected(), hit.clone()]).end, limit);
    let unknown = StepEnd::UsageLimit { until: None };
    assert_eq!(cut_after(&[hit]).end, unknown);
    assert_eq!(cut_after(std::slice::from_ref(&expired)).end, login);
    // Also if an earlier result was fine.
    assert_eq!(end(&format!("{BUILD}{expired}\n"), 1).end, login);
}

#[test]
fn a_limit_or_login_is_forgotten_when_the_agent_goes_on() {
    let expired = said("Failed to authenticate", Some("authentication_failed"));
    let events = [expired.clone(), said("Not logged in, it says.", None)];
    assert!(failure(&cut_after(&events)).0);
    let events = [rejected(), expired, said("Now the change.", None)];
    assert!(failure(&cut_after(&events)).0);

    let crash = json!({
        "type": "result", "subtype": "error_during_execution", "is_error": true,
    });
    let events = [rejected(), said("Now the change.", None), crash];
    assert!(failure(&cut_after(&events)).0);
}

#[test]
fn a_limit_keeps_its_time_if_its_message_has_no_error() {
    let words = "You’ve hit your session limit · resets 3:45pm";
    let result = json!({
        "type": "result", "subtype": "success", "is_error": true, "result": words,
    });
    let limit = StepEnd::UsageLimit { until: Some(RESET) };

    let events = [rejected(), said(words, None), result];
    assert_eq!(cut_after(&events).end, limit);
    assert_eq!(cut_after(&events[..2]).end, limit);
}

#[test]
fn a_failed_start_is_judged_by_its_reason() {
    let start = |reason: &str| {
        let output = result(&json!({
            "subtype": "error_during_execution", "is_error": true, "result": null,
            "startup_failure_reason": reason,
        }));
        end(&output, 1)
    };
    let login = StepEnd::Login("claude auth login".into());
    assert_eq!(start("gateway_signin_required").end, login);
    for reason in [
        "org_verify_failed",
        "remote_settings_required_unavailable",
        "org_config_required_unavailable",
        "worktree_unverified",
    ] {
        assert!(failure(&start(reason)).0, "{reason}");
    }
    for reason in ["org_config_refused", "proxy_invalid", "brand_new"] {
        assert!(!failure(&start(reason)).0, "{reason}");
    }
}

/// No limit lasts longer than a week. So something else wrote this line, such as
/// a command of the agent.
#[test]
fn a_limit_that_ends_too_late_has_no_time() {
    let now = NOW.as_second();
    let day = 24 * 3600;
    for (after, is_known) in [(7 * day, true), (8 * day, true), (8 * day + 1, false)] {
        let mut event = rejected();
        event["rate_limit_info"]["resetsAt"] = json!(now + after);
        let until = Timestamp::from_second(now + after)
            .ok()
            .filter(|_| is_known);
        assert_eq!(cut_after(&[event]).end, StepEnd::UsageLimit { until });
    }
}
