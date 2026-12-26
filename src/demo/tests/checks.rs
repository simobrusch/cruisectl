//! The made-up answers to `:ready`.

use tokio_util::sync::CancellationToken;

use super::*;
use crate::ai::{Answer, Choice, Program};
use crate::demo::programs;
use crate::domain::Readiness;
use crate::ready::{read_answer, ready_job, rules};

#[tokio::test(start_paused = true)]
async fn some_stories_are_ready_and_others_have_questions() {
    let ports = ports(now());
    let choice = Choice {
        program: Program::Claude,
        model: None,
        allowed: vec![Program::Claude],
        services: Vec::new(),
        variables: Vec::new(),
    };
    let (programs, cancel) = (programs(), CancellationToken::new());
    let (mut ready, mut unclear) = (0, 0);
    for story in jira(&ports).await.stories {
        let details = ports.jira.details(&story.key, None).await;
        let details = details.expect("a story of the demo");
        if rules(&details).is_some() {
            continue;
        }
        let job = ready_job(&details, None);
        let reply = programs.run(&choice, &job, &cancel);
        let Answer::Checked(value) = reply.await.expect("an answer").answer else {
            panic!("an answer in the form that was asked for");
        };
        let answer = read_answer(&value).expect("an answer about a story");
        match answer.readiness {
            Readiness::Ready => ready += 1,
            Readiness::Unclear(_) => {
                assert!(!answer.questions.is_empty());
                unclear += 1;
            }
            other => panic!("not {other:?}"),
        }
    }
    assert!(ready > 0 && unclear > 0, "{ready} and {unclear}");
}
