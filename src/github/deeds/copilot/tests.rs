use std::time::Duration;

use reqwest::Method;
use serde_json::{Value, json};

use crate::domain::{Deed, Effort, Made};
use crate::github::deeds::fixture::{
    about, changes, found, found_without_time, github, head, now, pr, send,
};
use crate::github::error::Failed;
use crate::github::fake::{API, Data, Reply};
use crate::github::reader::Reader;
use crate::ports::{Found, Sent};

const COPILOT: &str = "/repos/shop/pay/pulls/7/copilot-code-review";

fn before() -> Data {
    Data::default().query("PrNow", about(&now()))
}

fn copilot(effort: Effort) -> Deed {
    Deed::AskCopilot {
        pr: pr(),
        head: head(),
        effort,
    }
}

/// What becomes of the wish after this answer of GitHub.
async fn asked(reply: Reply) -> Result<Made, Failed> {
    let (fake, client) = github(before()).await;
    fake.on("POST", API, COPILOT, reply);
    let made = send(&client, &copilot(Effort::Lite)).await;
    assert_eq!(changes(&fake).len(), 1, "each one costs money");
    made
}

fn denied(status: u16, reason: &str) -> Reply {
    let body = json!({"message": "No.", "failure_reason": reason});
    Reply::json(status, &body)
}

#[tokio::test(start_paused = true)]
async fn copilot_gets_the_effort_that_the_user_chose() {
    for (effort, name) in [
        (Effort::Lite, "lite"),
        (Effort::Balanced, "balanced"),
        (Effort::Max, "max"),
    ] {
        let (fake, client) = github(before()).await;
        fake.on("POST", API, COPILOT, Reply::json(201, &json!({})));
        assert_eq!(send(&client, &copilot(effort)).await, Ok(Made::Done));
        assert_eq!(changes(&fake)[0].json(), json!({"review_effort": name}));
    }
}

/// Somebody else or a rule of the repo can have asked in the same moment.
#[tokio::test(start_paused = true)]
async fn a_review_that_is_on_its_way_is_as_good_as_asked_for() {
    let without_reason = Reply::says(409, "A request is already pending.");
    for reply in [denied(409, "REQUEST_CONFLICT"), without_reason] {
        assert_eq!(asked(reply).await, Ok(Made::Done));
    }
    // This reason says that nothing is on its way.
    let made = asked(denied(409, "REVIEWER_UNAVAILABLE")).await;
    assert!(matches!(made, Err(Failed::Refused(_))), "{made:?}");
}

#[tokio::test(start_paused = true)]
async fn a_refusal_says_why_and_what_to_do() {
    for (status, reason, expected) in [
        (
            422,
            "NO_QUOTA_REMAINING",
            "You have no reviews by Copilot left. Look at your Copilot plan on GitHub, or \
             review it without Copilot.",
        ),
        (
            422,
            "ACTOR_INELIGIBLE",
            "Your account can't ask Copilot for reviews. Look at your Copilot plan on GitHub, or \
             review it without Copilot.",
        ),
        (
            422,
            "LICENSED_ORGANIZATION_UNAVAILABLE",
            "The organization that gives you Copilot isn't available. Look at your Copilot plan \
             on GitHub, or review it without Copilot.",
        ),
        (
            422,
            "REPOSITORY_INELIGIBLE",
            "Copilot can't review in shop/pay. Ask its owner to turn that on, or review it \
             without Copilot.",
        ),
        (
            422,
            "APP_NOT_INSTALLED",
            "Copilot can't review in shop/pay. Ask its owner to turn that on, or review it \
             without Copilot.",
        ),
        (
            403,
            "ACTOR_FLAGGED",
            "GitHub has blocked you or the owner of shop/pay for this. Ask the support of \
             GitHub, or review it without Copilot.",
        ),
    ] {
        let refused = Err(Failed::Refused(expected.into()));
        assert_eq!(asked(denied(status, reason)).await, refused, "{reason}");
    }
}

/// GitHub names the levels that there are.
#[tokio::test(start_paused = true)]
async fn an_unknown_refusal_is_told_in_the_words_of_github() {
    let words = "Available effort levels: lite";
    for reason in ["INVALID_REVIEW_EFFORT", "SOMETHING_NEW"] {
        let body = json!({"message": words, "failure_reason": reason});
        let refused = Err(Failed::Refused(words.into()));
        assert_eq!(asked(Reply::json(422, &body)).await, refused, "{reason}");
    }
}

/// Without its own reason, something in between can have said it after the wish went
/// through.
#[tokio::test(start_paused = true)]
async fn only_with_a_known_reason_is_it_sure_that_a_busy_copilot_was_not_asked() {
    let busy = "Copilot can't review right now. Try again later.";
    for reason in [
        "REQUEST_FAILED",
        "REVIEWER_UNAVAILABLE",
        "REQUEST_UNAVAILABLE",
    ] {
        let refused = Err(Failed::Refused(busy.into()));
        assert_eq!(asked(denied(503, reason)).await, refused, "{reason}");
    }
    for reply in [Reply::says(503, "No."), denied(503, "SOMETHING_NEW")] {
        let made = asked(reply).await;
        assert!(matches!(made, Err(Failed::NoAnswer(_))), "{made:?}");
    }
}

/// Everything else would stand still for it.
#[tokio::test(start_paused = true)]
async fn a_limit_or_trouble_of_copilot_is_none_of_github() {
    const OTHER: &str = "/repos/shop/pay/actions/runs/8/cancel";
    for (status, reason, why) in [
        (
            429,
            "RATE_LIMITED",
            "Copilot was asked for too many reviews. Try again later.",
        ),
        (
            503,
            "REVIEWER_UNAVAILABLE",
            "Copilot can't review right now. Try again later.",
        ),
    ] {
        let (fake, client) = github(before()).await;
        let busy = denied(status, reason).header("Retry-After", "600");
        fake.on("POST", API, COPILOT, busy);
        fake.on("POST", API, OTHER, Reply::json(202, &json!({})));

        let made = send(&client, &copilot(Effort::Lite)).await;

        assert_eq!(made, Err(Failed::Refused(why.into())));
        tokio::time::sleep(Duration::from_secs(2)).await;
        let at = ["repos", "shop", "pay", "actions", "runs", "8", "cancel"];
        let other = client.send("101", Method::POST, &at, &json!({})).await;
        assert!(other.is_ok(), "{status}: {other:?}");
    }
}

#[tokio::test(start_paused = true)]
async fn a_limit_without_that_reason_is_one_of_github() {
    let made = asked(Reply::says(429, "Slow down.")).await;
    assert!(matches!(made, Err(Failed::Limit { .. })), "{made:?}");
}

/// Each review costs money, so nobody may ask twice by accident.
#[tokio::test(start_paused = true)]
async fn a_lost_wish_to_copilot_is_only_found_or_unclear() {
    let event = |login: &str, by: u64, at: &str| -> Value {
        json!({
            "createdAt": at,
            "actor": {"databaseId": by},
            "requestedReviewer": {"login": login},
        })
    };
    let at = "2026-12-24T10:00:05Z";
    for (event, expected) in [
        (
            event("copilot-pull-request-reviewer", 101, at),
            Found::Made(Made::Done),
        ),
        (event("lena", 101, at), Found::Unclear),
        // Another bot, which writes code.
        (event("copilot-swe-agent", 101, at), Found::Unclear),
        (event("Copilot", 102, at), Found::Unclear),
        (
            event("Copilot", 101, "2026-12-24T10:00:04Z"),
            Found::Unclear,
        ),
    ] {
        let pr = json!({"timelineItems": {"nodes": [event]}});
        let data = Data::default().query("LastWishes", about(&pr));
        assert_eq!(found(data, &copilot(Effort::Lite), None).await, expected);
    }
}

fn wish_of(by: u64) -> Data {
    let event = json!({
        "createdAt": "2026-12-24T10:00:05Z",
        "actor": {"databaseId": by},
        "requestedReviewer": {"login": "Copilot"},
    });
    let pr = json!({"timelineItems": {"nodes": [event]}});
    Data::default().query("LastWishes", about(&pr))
}

/// An older wish could pass for the lost one.
#[tokio::test(start_paused = true)]
async fn a_wish_to_copilot_that_nobody_knows_the_time_of_is_unclear() {
    let found = found_without_time(wish_of(101), &copilot(Effort::Lite)).await;
    assert_eq!(found, Found::Unclear);
}

/// The user can have logged in as somebody else since, and a second wish costs again.
#[tokio::test(start_paused = true)]
async fn a_lost_wish_of_an_earlier_login_is_found_too() {
    let find = async |by: u64| {
        let (_fake, client) = github(wish_of(by)).await;
        let sent = Sent {
            since: Some("2026-12-24T10:00:05Z".parse().expect("a time")),
            earlier: vec!["102".into()],
            ..Sent::default()
        };
        let reader = Reader::new(client.for_user());
        super::find(&reader, &copilot(Effort::Lite), &sent).await
    };
    for ours in [101, 102] {
        assert_eq!(find(ours).await, Ok(Found::Made(Made::Done)), "{ours}");
    }
    assert_eq!(find(103).await, Ok(Found::Unclear));
}
