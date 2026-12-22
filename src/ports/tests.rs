use super::*;
use crate::domain::samples::{at, status};

#[tokio::test]
async fn nothing_is_connected() {
    let ports = not_connected();
    let (id, key) = (IssueId("10001".into()), StoryKey("PAY-1".into()));
    let to_done = StatusMove {
        id: id.clone(),
        key: key.clone(),
        expected: status("To Do").id,
        to: vec![status("Done").id],
        via: None,
        fields: Vec::new(),
    };
    let first = RankMove {
        id,
        key,
        place: Place::Before(StoryKey("PAY-2".into())),
        expected: Spot::default(),
    };
    let to_backlog = SprintMove {
        stories: Vec::new(),
        to: None,
    };
    let jira = Err(PortError::NotConnected("Jira"));

    assert_eq!(ports.jira.fetch(&Ask::everything()).await.map(|_| ()), jira);
    assert_eq!(ports.jira.move_story(&to_done).await.map(|_| ()), jira);
    assert_eq!(ports.jira.rank(&first).await, jira);
    assert_eq!(ports.jira.set_sprint(&to_backlog).await.map(|_| ()), jira);
    assert_eq!(
        ports.github.fetch().await.map(|_| ()),
        Err(PortError::NotConnected("GitHub"))
    );
    assert_eq!(
        ports.agents.sessions().await.map(|_| ()),
        Err(PortError::NotConnected("any agent"))
    );
}

#[test]
fn errors_read_as_plain_english() {
    let way = |label: &str| Choice {
        via: "31".into(),
        label: label.into(),
    };
    let field = |name: &str| FieldAsk {
        id: "x".into(),
        name: name.into(),
        options: Vec::new(),
    };
    let cases = [
        (
            PortError::NotConnected("Jira"),
            "No connection to Jira yet.",
        ),
        (
            PortError::NotConnected("any agent"),
            "No connection to any agent yet.",
        ),
        (PortError::Offline, "You're offline."),
        (PortError::Refused("Not allowed.".into()), "Not allowed."),
        (
            PortError::Changed { now: "Done".into() },
            "It changed in the meantime. It is now in Done.",
        ),
        (
            PortError::Busy { until: at(3_660) },
            "The service is busy. Try again after 01:01 UTC.",
        ),
        (
            PortError::Choose(vec![way("Approve"), way("Skip")]),
            "Jira knows several ways: Approve, Skip.",
        ),
        (
            PortError::NeedsFields(vec![field("Resolution"), field("Team")]),
            "Jira needs more for this: Resolution, Team.",
        ),
        (PortError::Other("Jira is slow.".into()), "Jira is slow."),
        (
            PortError::NoAnswer("The connection broke off.".into()),
            "The connection broke off.",
        ),
    ];

    for (error, text) in cases {
        assert_eq!(error.to_string(), text);
    }
}

#[test]
fn a_problem_with_the_login_says_what_to_do() {
    for (problem, advice) in [
        (LoginProblem::Rejected, "Create a new one"),
        (LoginProblem::MissingScope, "more permissions"),
        (LoginProblem::Blocked, "with your browser"),
        (LoginProblem::NoLicense, "Ask an administrator"),
    ] {
        let text = PortError::Login(problem).to_string();
        assert!(text.contains(advice), "{text}");
    }
}
