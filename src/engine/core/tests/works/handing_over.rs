//! What has to be true before an agent gets a story.

use super::*;

const OTHER_OFFER: &str = "The branch, an agent or a model changed, so no agent has begun. Close the form and press s to see it again.";

#[tokio::test(start_paused = true)]
async fn a_story_that_is_handed_over_is_shown_and_built() {
    let office = Office::open(Plan::default()).await;

    office.begin().await;

    let [work] = &office.works()[..] else {
        panic!("one work");
    };
    assert_eq!((&work.story, &*work.repo), (&key(STORY), REPO));
    assert_eq!(work.account, office.t.now().account);
    assert_eq!(work.agent.as_deref(), Some("claude"));
    assert!(work.branch.starts_with("feat/PAY-155-"), "{}", work.branch);

    let work = office.until_phase(Phase::Clean).await;
    assert!(work.pr.is_some());
    let list = crate::domain::work_list(&office.t.now());
    let reasons = list.needs_you.iter().map(|item| &*item.reason);
    assert!(
        reasons
            .into_iter()
            .any(|reason| reason == "ready for the team")
    );
}

/// An agent may only do what the user has seen and allowed.
#[tokio::test(start_paused = true)]
async fn nothing_begins_if_something_is_in_the_way() {
    let office = Office::open(Plan::default()).await;
    let right = office.handing_over();
    let cases = [
        (
            HandOver {
                account: Some(crate::domain::samples::account()),
                ..right.clone()
            },
            "The account changed, so no agent has begun. Close the form and press s to see it again.",
        ),
        (
            HandOver {
                me: Some("somebody".into()),
                ..right.clone()
            },
            "You are logged in to GitHub as somebody else now. Look at it again first.",
        ),
        (
            HandOver {
                story: key("PAY-1"),
                ..right.clone()
            },
            "Can't find PAY-1.",
        ),
        (
            HandOver {
                repo: "shop/other".into(),
                ..right.clone()
            },
            "Your settings have no repo shop/other. Add it with the agents that may see its code.",
        ),
        (
            HandOver {
                agent: Some("copilot".into()),
                ..right.clone()
            },
            "Your settings don't allow copilot in shop/billing-api. Add it to \"agents\" there.",
        ),
        (
            HandOver {
                model: Some("opus".into()),
                ..right.clone()
            },
            OTHER_OFFER,
        ),
        (
            HandOver {
                branch: "feat/PAY-155".into(),
                ..right.clone()
            },
            OTHER_OFFER,
        ),
        (
            HandOver {
                reviewer: Reviewer {
                    model: Some("opus".into()),
                    ..right.reviewer.clone()
                },
                ..right.clone()
            },
            OTHER_OFFER,
        ),
    ];
    for (wrong, text) in cases {
        let outcome = office.t.engine.work(WorkRequest::Start(wrong)).await;
        assert_eq!(outcome, failed(text));
    }

    office.set(Ok("agents = []"));
    let broken = office
        .t
        .engine
        .work(WorkRequest::Start(right.clone()))
        .await;
    assert!(
        matches!(&broken, Failed(why) if why.contains("line ")),
        "{broken:?}"
    );
    assert_eq!(office.works(), []);
    assert_eq!(office.world.truth().runs, []);
}

#[tokio::test(start_paused = true)]
async fn with_several_agents_the_settings_have_to_name_one() {
    let office = Office::open(Plan::default()).await;
    let several = |rest: &str| of_repo(rest).replace("[\"claude\"]", "[\"copilot\", \"claude\"]");
    *office.settings.lock().expect("no panic") = Ok(several(""));
    let request = || WorkRequest::Start(office.handing_over());
    let text = "Your settings allow several agents in shop/billing-api. Name one there, like \
        agent = \"claude\".";
    assert_eq!(office.t.engine.work(request()).await, failed(text));

    *office.settings.lock().expect("no panic") = Ok(several("agent = \"claude\""));
    office.begin().await;
}

/// The review comes after the push, which would be late to hear of it.
#[tokio::test(start_paused = true)]
async fn a_reviewer_that_can_not_work_is_told_before_the_work_begins() {
    let office = Office::open(Plan::default()).await;
    for (reviewer, text) in [
        (
            "gemini",
            "gemini can't work on a story by itself yet, only claude or opencode can. Your \
             settings name it as the \"reviewer\".",
        ),
        (
            "opencode",
            "Your settings name no single model of opencode for shop/billing-api. Name the same \
             one in all folders of it, like agents = [\"opencode: anthropic/claude-sonnet-5\"].",
        ),
    ] {
        let rest = format!("agent = \"claude\"\nreviewer = \"{reviewer}\"");
        let agents = format!("[\"claude\", \"{reviewer}\"]");
        let settings = of_repo(&rest).replace("[\"claude\"]", &agents);
        *office.settings.lock().expect("no panic") = Ok(settings);
        let request = WorkRequest::Start(office.handing_over());
        assert_eq!(office.t.engine.work(request).await, failed(text));
    }
    assert_eq!(office.world.truth().runs, []);
    assert!(office.works().is_empty());
}

/// Its title can change, and with it the name of the branch.
#[tokio::test(start_paused = true)]
async fn a_story_has_one_agent_at_a_time() {
    let office = Office::open(Plan::default()).await;
    let id = office.begin().await;
    office.set(Ok("branch = \"other/{key}\""));

    let request = || WorkRequest::Start(office.handing_over());
    let text = "PAY-155 is with an agent already. Finish or drop that first.";
    assert_eq!(office.t.engine.work(request()).await, failed(text));

    assert_eq!(office.tell(id, UserWish::Drop).await, done(""));
    let again = office.t.engine.work(request()).await;
    assert_eq!(again, done("PAY-155 is handed to claude."));
    assert_eq!(office.works().len(), 2);
}

#[tokio::test(start_paused = true)]
async fn a_host_that_is_closed_takes_no_story() {
    let mut office = Office::closed(Plan::default()).await;
    office.run_with(office.host().closed("Not yet."));
    office.until("loaded", |now| now.works.is_some()).await;

    let request = WorkRequest::Start(office.handing_over());
    assert_eq!(office.t.engine.work(request).await, failed("Not yet."));
    assert_eq!(office.works(), []);
}
