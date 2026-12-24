//! What the user may do, and what Jira says if it is nothing.

use super::*;
use crate::domain::{Denied, Right};
use crate::jira::refused;
use crate::jira::{Rights, rights};
use crate::ports::LoginProblem;

const PERMISSIONS: &str = "/rest/api/3/mypermissions";

/// What a user without these permissions may do.
async fn without(permissions: &[&'static str]) -> Rights {
    let fake = Fake::start();
    let mut data = Data::scrum();
    data.denied = permissions.to_vec();
    fake.hold(data);
    let rights = rights(&client(&fake), "PAY").await.expect("should read");
    assert_eq!(fake.seen().len(), 1);
    assert_eq!(param(&fake.seen()[0], "projectKey"), ["PAY"]);
    rights
}

#[tokio::test(start_paused = true)]
async fn each_change_needs_its_permissions() {
    use Right::{Move, Plan, Rank, Sprints};

    let cases: [(&[&str], &[Right]); 5] = [
        (&[], &[]),
        (&["TRANSITION_ISSUES"], &[Move]),
        (&["SCHEDULE_ISSUES"], &[Rank, Plan]),
        // Some sites let people rank without this one.
        (&["EDIT_ISSUES"], &[Plan]),
        (&["MANAGE_SPRINTS_PERMISSION"], &[Sprints]),
    ];
    for (missing, denied) in cases {
        let rights = without(missing).await;

        assert!(rights.can_see);
        assert_eq!(rights.denied, denied, "{missing:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_hidden_project_is_no_technical_error() {
    let fake = Fake::start();
    let text = "No project could be found with key 'PAY'.";
    fake.on("GET", SITE, PERMISSIONS, Reply::error(404, text));

    let rights = rights(&client(&fake), "PAY").await;

    assert!(!rights.expect("an answer").can_see);
}

/// Jira can hide a wrong login behind a missing page.
#[tokio::test(start_paused = true)]
async fn a_wrong_login_is_not_a_hidden_project() {
    let fake = Fake::start();
    let reply = Reply::error(404, "Not found").header(REASON, "AUTHENTICATED_FAILED");
    fake.on("GET", SITE, PERMISSIONS, reply);

    let error = rights(&client(&fake), "PAY").await.expect_err("fails");

    assert_eq!(error, refused(LoginProblem::Rejected));
}

#[tokio::test(start_paused = true)]
async fn the_board_says_what_is_denied() {
    let mut data = Data::scrum();
    data.denied = vec!["TRANSITION_ISSUES"];

    let (_reader, read) = Reader::with(data).await;

    let denied = Denied {
        project: "PAY".into(),
        right: Right::Move,
    };
    assert_eq!(read.denied, [denied]);
}

#[tokio::test(start_paused = true)]
async fn what_is_denied_stays_while_jira_does_not_tell() {
    let mut data = Data::scrum();
    data.denied = vec!["TRANSITION_ISSUES"];
    let (reader, before) = Reader::with(data).await;
    reader
        .fake
        .edit(|data| data.broken.insert(PERMISSIONS.into(), trouble()));

    let fetched = reader.jira.fetch(&Ask::everything()).await;

    let data = fetched.expect("should read").data.expect("data");
    assert_eq!((before.denied.len(), data.denied), (1, before.denied));
}
