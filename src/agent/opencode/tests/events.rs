use super::*;
use crate::agent::lines::MOST_LINE;

/// All that isn't only a sign of life.
fn shown(signs: Vec<Sign>) -> Vec<Sign> {
    let alive = |sign: &Sign| *sign != Sign::Alive;
    signs.into_iter().filter(alive).collect()
}

#[test]
fn it_tells_what_the_agent_does() {
    let words = |text: &str| Sign::Words(text.into());
    let tool = |name: &str| Sign::Tool(name.into());

    let expected = [
        words("I look at the total first."),
        tool("read"),
        tool("edit"),
        tool("read"),
        tool("shell"),
        words("The total now has the discount."),
    ];
    assert_eq!(shown(signs(BUILD)), expected);
}

#[test]
fn unknown_events_are_skipped() {
    let new = "\n{\"type\":\"background_wait\",\"jobs\":[]}\n{\"type\":\"new\",\"part\":7}\n{}\n";
    let output = BUILD.replace('\n', new);

    let (some, end) = read(&writer(), output.as_bytes(), Some(0));

    assert_eq!(shown(some), shown(signs(BUILD)));
    assert!(matches!(end.end, StepEnd::Done(_)), "{end:?}");
}

#[test]
fn half_a_line_waits() {
    let (first, second) = BUILD.split_at(BUILD.len() / 2);
    let mut program = program(&writer());
    let mut lines = Lines::default();

    for part in [first, second] {
        for line in lines.take(part.as_bytes()) {
            program.read(&line);
        }
    }

    assert!(matches!(program.end(Some(0), TOOK).end, StepEnd::Done(_)));
}

#[test]
fn a_huge_line_is_cut() {
    let huge = |size: usize| {
        let output = "x".repeat(size);
        json!({"type": "tool_use", "part": {"tool": "read", "state": {"output": output}}})
    };
    let (turn, rest) = BUILD.split_once('\n').expect("lines");
    let within = format!("{turn}\n{}\n{rest}", huge(2 * MOST_LINE));
    assert!(matches!(end(&within, 0).end, StepEnd::Done(_)));

    // It could have been an error.
    let after = format!("{BUILD}{}\n", huge(2 * MOST_LINE));
    let end = end(&after, 0);
    let (again, why) = failure(&end);
    assert!(again && why.contains("can't read"), "{why}");
}

#[test]
fn an_unknown_tool_ends_it() {
    let used = |tool: &str, status: &str| {
        with(BUILD, "tool_use", |event| {
            event["part"]["tool"] = json!(tool);
            event["part"]["state"]["status"] = json!(status);
        })
    };
    for tool in ["jira_delete", "webfetch", "subagent", "a b\u{1b}[31m", ""] {
        let output = used(tool, "completed");
        let (signs, end) = read(&writer(), output.as_bytes(), Some(0));

        assert!(signs.iter().any(|sign| matches!(sign, Sign::Strange(_))));
        let (again, why) = failure(&end);
        assert!(!again && why.starts_with("OpenCode used the tool"), "{why}");
        assert!(!why.contains('\u{1b}') && end.words.contains("Update cruisectl"));
    }
    // It wasn't run then.
    assert!(matches!(
        end(&used("webfetch", "error"), 0).end,
        StepEnd::Done(_)
    ));

    // What only a writer may use.
    let output = used("shell", "completed");
    let (_, end) = read(
        &StepJob {
            shape: None,
            ..reader()
        },
        output.as_bytes(),
        Some(0),
    );
    assert!(!failure(&end).0);
}

#[test]
fn it_says_when_it_tries_again() {
    let retry = json!({
        "type": "retry", "messageID": "msg_3", "attempt": 2, "nextRetryAt": 1_798_030_060_000_i64,
        "error": {"type": "provider.rate-limit", "message": "Slow down"},
    });
    let (first, last) = BUILD.trim_end().rsplit_once('\n').expect("lines");
    let output = format!("{first}\n{retry}\n{last}\n");

    let (signs, end) = read(&writer(), output.as_bytes(), Some(0));

    let at = Timestamp::from_second(1_798_030_060).ok();
    assert!(signs.contains(&Sign::Retry { at }));
    // It went on, so that is over.
    assert!(matches!(end.end, StepEnd::Done(_)), "{end:?}");
    // Otherwise it explains the end.
    let cut = format!("{first}\n{retry}\n");
    let (_, end) = read(&writer(), cut.as_bytes(), None);
    assert_eq!(end.end, StepEnd::UsageLimit { until: None });
}

/// Models often know the tool by this name. `OpenCode` then runs its own shell and tells
/// the name that the model used.
#[test]
fn a_command_under_another_name_is_one_of_the_shell() {
    for tool in ["bash", "Bash"] {
        let output = with(BUILD, "tool_use", |event| {
            event["part"]["tool"] = json!(tool);
            event["part"]["state"]["status"] = json!("completed");
        });
        assert!(matches!(end(&output, 0).end, StepEnd::Done(_)), "{tool}");

        // Who may only read has no shell, whatever it is called.
        let (signs, _) = read(&reader(), output.as_bytes(), Some(0));
        let is_strange = |sign: &Sign| *sign == Sign::Tool(tool.into());
        let at = signs.iter().position(is_strange).expect("the tool");
        assert!(matches!(signs[at + 1], Sign::Strange(_)), "{tool}");
    }
}
