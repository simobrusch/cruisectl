use super::*;
use crate::domain::samples::{at, status};

fn not_there(service: &'static str) -> PortError {
    PortError::NotConnected {
        service,
        next: String::new(),
    }
}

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
    let jira = Err(not_there("Jira"));

    let planned = ports.jira.set_sprint(&to_backlog).await;
    assert_eq!(ports.jira.fetch(&Ask::everything()).await.map(|_| ()), jira);
    let details = ports.jira.details(&to_done.key, None).await;
    assert_eq!(details.map(|_| ()), jira);
    assert_eq!(ports.jira.move_story(&to_done).await.map(|_| ()), jira);
    assert_eq!(ports.jira.rank(&first).await, jira);
    assert_eq!(planned.map(|_| ()).map_err(|failed| failed.error), jira);
    assert_eq!(
        ports.github.fetch().await.map(|_| ()),
        Err(not_there("GitHub"))
    );
    assert_eq!(
        ports.agents.sessions().await.map(|_| ()),
        Err(not_there("any agent"))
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
        (not_there("Jira"), "No connection to Jira yet."),
        (not_there("any agent"), "No connection to any agent yet."),
        (
            PortError::NotConnected {
                service: "Jira",
                next: "Run: cruisectl setup".into(),
            },
            "No connection to Jira yet. Run: cruisectl setup",
        ),
        (PortError::Offline, "You're offline."),
        (PortError::Refused("Not allowed.".into()), "Not allowed."),
        (PortError::NotSent("Too slow.".into()), "Too slow."),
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
        (
            LoginProblem::Rejected,
            "Create a new one at https://id.atlassian.com/manage-profile/security/api-tokens, \
             then run: cruisectl login jira",
        ),
        (
            LoginProblem::MissingScope,
            "then run: cruisectl login jira",
        ),
        (LoginProblem::Blocked, "in your browser"),
        (LoginProblem::NoLicense, "Ask your Jira administrator"),
    ] {
        let text = PortError::Login(problem).to_string();
        assert!(text.contains(advice), "{text}");
    }
}
