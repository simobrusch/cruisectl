use super::*;
use crate::domain::fixtures::at;

/// An optional check of a workflow that started at the first second.
pub fn check(name: &str, state: CheckState) -> Check {
    Check {
        name: name.into(),
        workflow: Some("ci".into()),
        event: Some("pull_request".into()),
        workflow_id: Some(1),
        pr: Some(1),
        app: Some(1),
        run: Some(1),
        attempt: Some(1),
        state,
        need: Need::Optional,
        job: Some(1),
        url: None,
        at: Some(at(1)),
    }
}

/// A required check that any app may report.
pub fn required(name: &str) -> Required {
    Required {
        name: name.into(),
        app: None,
    }
}

#[test]
fn a_name_from_outside_can_not_disturb_a_text() {
    let long = "x".repeat(500);
    let cases = [
        ("build / linux", "\"build / linux\""),
        ("a\u{1b}[31m\u{202e}b\n c", "\"a[31mb c\""),
        ("ok\" passed. \"", "\"ok' passed. '\""),
        ("\u{200b} ", "without a name"),
        (&long, &format!("\"{}…\"", "x".repeat(100))),
    ];

    for (name, shown) in cases {
        assert_eq!(quoted(name), shown);
    }
}
