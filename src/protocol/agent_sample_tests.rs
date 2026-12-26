//! The messages about agents in terminals in the sample.

use super::*;

/// Fails to compile when a variant is added. Then add it to the sample too.
fn check_that_the_sample_has_all_variants() {
    let _ = |request: AgentRequest, answer: AgentAnswer| {
        match request {
            AgentRequest::Look(_) | AgentRequest::Start(_) => {}
        }
        match answer {
            AgentAnswer::Offer(_)
            | AgentAnswer::Changed(_)
            | AgentAnswer::Started(_)
            | AgentAnswer::NeedsLogin { .. }
            | AgentAnswer::Failed(_) => {}
        }
    };
}

fn offer() -> AgentOffer {
    let agent = |id: &str, model: Option<&str>, why_not: Option<&str>| AgentKind {
        id: id.into(),
        name: "Claude Code".into(),
        model: model.map(Into::into),
        why_not: why_not.map(Into::into),
        by_itself: match why_not {
            None => Ok(Alone {
                model: model.map(Into::into),
                reviewer: Reviewer {
                    id: "opencode".into(),
                    name: "OpenCode".into(),
                    model: Some("openai/gpt-5".into()),
                },
            }),
            Some(why) => Err(why.into()),
        },
    };
    let repo = |branch, agents| AgentRepo {
        name: "shop/pay".into(),
        branch,
        agents,
        has_tests: true,
    };
    AgentOffer {
        story: key(),
        title: "Pay by card".into(),
        repos: vec![
            repo(
                Ok("feat/PAY-1-pay-by-card".into()),
                vec![agent("claude", Some("opus"), None)],
            ),
            repo(
                Err("That can't be a branch.".into()),
                vec![agent("copilot", None, Some("Not yet."))],
            ),
        ],
        instructions: "Build it.".into(),
        task: "# Rules".into(),
        by_itself: Some(ByItself {
            hours: 4,
            dollars: 20,
        }),
    }
}

pub fn to_engine() -> Vec<ToEngine> {
    check_that_the_sample_has_all_variants();
    let start = AgentStart {
        story: key(),
        repo: "shop/pay".into(),
        agent: "claude".into(),
        model: Some("opus".into()),
        branch: "feat/PAY-1-pay-by-card".into(),
        instructions: "Build it.".into(),
        task: "# Rules".into(),
    };
    let requests = [
        AgentRequest::Look(key()),
        AgentRequest::Start(Box::new(start)),
    ];
    let ask = |request| ToEngine::Agent {
        ask: 1,
        account: Some(account()),
        request: Box::new(request),
        size: Size {
            columns: 80,
            rows: 24,
        },
    };
    requests.map(ask).into()
}

pub fn to_ui() -> Vec<ToUi> {
    let answers = [
        AgentAnswer::Offer(Box::new(offer())),
        AgentAnswer::Changed(Box::new(offer())),
        AgentAnswer::Started(Uuid::nil()),
        AgentAnswer::NeedsLogin {
            why: "There is no login.".into(),
            command: "claude auth login".into(),
            notes: vec!["The branch was there already.".into()],
        },
        AgentAnswer::Failed("Not now.".into()),
    ];
    let tell = |answer| ToUi::Agent {
        ask: 1,
        answer: Box::new(answer),
    };
    answers.map(tell).into()
}
