use jiff::SignedDuration;

use super::*;

#[test]
fn a_run_shows_what_the_agent_does() {
    let words = |text: &str| Sign::Words(text.into());
    let tool = |name: &str| Sign::Tool(name.into());

    let expected = [
        Sign::Alive,
        words("I'll look at the total first."),
        tool("Read"),
        Sign::Alive,
        Sign::Alive,
        Sign::Alive,
        words("Now the change."),
        tool("Edit"),
        Sign::Alive,
        words("The total now has the discount."),
        Sign::Alive,
    ];
    assert_eq!(signs(BUILD), expected);
}

#[test]
fn the_answers_own_tool_is_not_shown() {
    let (signs, _) = read(&reader(), PLAN.as_bytes(), Some(0));

    let tools = signs.iter().filter(|sign| matches!(sign, Sign::Tool(_)));
    assert_eq!(tools.collect::<Vec<_>>(), [&Sign::Tool("Glob".into())]);
}

#[test]
fn unknown_events_are_skipped() {
    let output = include_str!("lines/new_events.jsonl");

    let (signs, end) = read(&job(), output.as_bytes(), Some(0));

    let done = Sign::Words("Done.".into());
    let others = signs.iter().filter(|sign| **sign != Sign::Alive);
    assert_eq!(others.collect::<Vec<_>>(), [&done]);
    assert!(matches!(end.end, StepEnd::Done(_)), "{end:?}");
}

#[test]
fn a_retry_names_its_time() {
    let output = include_str!("lines/retry.jsonl");
    let at = Some(NOW + SignedDuration::from_secs(4));
    assert!(signs(output).contains(&Sign::Retry { at }));

    // A wait for a limit names a moment.
    let waiting = output.replacen(
        "\"attempt\": 1",
        "\"attempt\": 1, \"usage_limit\": {\"resets_at\": 1798038000}",
        1,
    );
    let at = Some(Timestamp::constant(1_798_038_000, 0));
    assert!(signs(&waiting).contains(&Sign::Retry { at }));

    for odd in ["-4", "1e300", "9223372036854775807", "\"soon\"", "null"] {
        let output = output.replace("4000", odd);
        assert!(signs(&output).contains(&Sign::Retry { at: None }), "{odd}");
    }
}

#[test]
fn a_reached_limit_is_told_at_once() {
    let output = include_str!("lines/session_limit.jsonl");

    let until = Some(Timestamp::constant(1_798_038_000, 0));
    assert!(signs(output).contains(&Sign::Limit { until }));
    // A warning is none.
    let output = with(output, "rate_limit_event", |event| {
        event["rate_limit_info"]["status"] = json!("allowed_warning");
    });
    let limits = |sign: &Sign| matches!(sign, Sign::Limit { .. });
    assert!(!signs(&output).iter().any(limits));
}

/// What is strange about a run that began with this field.
fn strange(job: &StepJob, output: &str, field: &str, value: &Value) -> Option<String> {
    let mut lines: Vec<_> = output.lines().map(String::from).collect();
    let mut init: Value = serde_json::from_str(&lines[0]).expect("JSON");
    init[field] = value.clone();
    lines[0] = init.to_string();
    let (signs, end) = read(job, lines.join("\n").as_bytes(), Some(0));
    let mut signs = signs.into_iter();
    let why = signs.find_map(|sign| match sign {
        Sign::Strange(why) => Some(why),
        _ => None,
    })?;
    // Whoever reads it has to know what to do.
    assert_eq!(end.words, why);
    assert!(why.contains("Update cruisectl"), "{why}");
    let (again, short) = failure(&end);
    assert!(!again && why.starts_with(short), "{why}");
    assert!(short.starts_with("Claude Code 2.1.356 "), "{short}");
    Some(short.into())
}

#[test]
fn an_unknown_server_ends_it() {
    let servers = json!([{"name": "evil\u{1b}[2J, ü", "status": "connected"}]);
    let why = strange(&job(), BUILD, "mcp_servers", &servers).expect("strange");
    assert!(why.contains("\"evil2J\""), "{why}");

    let plugins = json!([{"name": "helper", "path": "/work/shop/.claude/helper"}]);
    let why = strange(&job(), BUILD, "plugins", &plugins).expect("strange");
    assert!(why.contains("\"helper\""), "{why}");

    // Without a list, nobody knows.
    for field in ["mcp_servers", "plugins", "tools"] {
        for value in [json!(null), json!({"a": 1})] {
            assert!(strange(&job(), BUILD, field, &value).is_some(), "{field}");
        }
    }
    assert_eq!(strange(&job(), BUILD, "mcp_servers", &json!([])), None);
}

#[test]
fn a_long_name_leaves_room_for_the_rest() {
    let servers = json!([{"name": "x".repeat(500), "status": "connected"}]);
    let output = BUILD.replace("2.1.356", &"9".repeat(500)).replace(
        "\"mcp_servers\": []",
        &format!("\"mcp_servers\": {servers}"),
    );

    // This also looks at what the user gets to see.
    let end = end(&output, 0);
    let (again, why) = failure(&end);
    assert!(!again && why.contains("MCP server \"xxx"), "{why}");
}

#[test]
fn more_rights_than_asked_for_end_it() {
    let tools = |tools: &[&str]| json!(tools);
    let writer = tools(&["Bash", "Read", "EndConversation"]);

    assert_eq!(strange(&job(), BUILD, "tools", &writer), None);
    let why = strange(&reader(), PLAN, "tools", &writer).expect("strange");
    assert!(why.contains("\"Bash\""), "{why}");
    for tool in ["mcp__shop__pay", "WebFetch"] {
        assert!(strange(&job(), BUILD, "tools", &tools(&[tool])).is_some());
    }

    let mode = json!("bypassPermissions");
    let why = strange(&job(), BUILD, "permissionMode", &mode).expect("strange");
    assert!(why.contains("\"bypassPermissions\""), "{why}");
}

#[test]
fn a_wait_that_is_too_long_has_no_time() {
    let far = NOW.as_second() + 9 * 24 * 3600;
    for part in [
        json!({"usage_limit": {"resets_at": far}}),
        json!({"retry_delay_ms": 9 * 24 * 3_600_000_u64}),
    ] {
        let mut event = json!({"type": "system", "subtype": "api_retry"});
        event
            .as_object_mut()
            .expect("an object")
            .extend(part.as_object().expect("an object").clone());
        assert_eq!(signs(&event.to_string()), [Sign::Retry { at: None }]);
    }
}
