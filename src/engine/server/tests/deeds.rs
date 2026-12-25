//! Deeds on GitHub, and what the clients have in front of them.

use super::*;
use crate::domain::samples::deeds;
use crate::domain::{Answered, Consent, Deed, ItemRef, PrId, RemarkId};

/// Who the demo is logged in as.
fn me(setup: &Setup) -> String {
    let me = setup.now().github_me.clone();
    me.expect("a login").id
}

async fn answer_to(client: &mut DuplexStream, me: Option<String>, deed: Deed) -> ActionOutcome {
    let deed = ToEngine::Do {
        id: 1,
        me,
        errand: Box::new(deed.into()),
        consent: Consent::Yes,
    };
    send(client, deed).await;
    outcome(client, 1).await.0
}

fn text(outcome: ActionOutcome) -> String {
    match outcome {
        ActionOutcome::Failed(text) => text,
        other => panic!("{other:?}"),
    }
}

/// Until the ports can do them.
#[tokio::test(start_paused = true)]
async fn every_deed_is_asked_about_or_answered_with_a_plain_no() {
    let setup = Setup::synced().await;
    let (mut client, _served) = setup.connect(1 << 20).await;

    let is_kept_here = |deed: &Deed| {
        let kept = matches!(deed, Deed::Answer { .. } | Deed::ForgetAnswer { .. });
        kept || matches!(deed, Deed::Link { .. } | Deed::ForgetLink { .. })
    };
    for deed in deeds().into_iter().filter(|deed| !is_kept_here(deed)) {
        let first = answer_to(&mut client, Some(me(&setup)), deed.clone()).await;
        let last = match first {
            ActionOutcome::NeedsConfirmation(_) => {
                answer_to(&mut client, Some(me(&setup)), deed).await
            }
            other => other,
        };
        if let ActionOutcome::NeedsTyped { word, .. } = last {
            assert_eq!(word, "production");
            continue;
        }
        let text = text(last);
        assert!(text.starts_with("Nothing was changed. "), "{text}");
    }
}

/// Otherwise a deed would go out in the name of somebody else.
#[tokio::test(start_paused = true)]
async fn a_deed_for_another_login_is_refused() {
    let setup = Setup::synced().await;
    let (mut client, _served) = setup.connect(1 << 20).await;

    for deed in deeds() {
        for other in [None, Some("somebody-else".to_string())] {
            let text = text(answer_to(&mut client, other, deed.clone()).await);
            let start = "Nothing was changed. You are logged in to GitHub as somebody else";
            assert!(text.starts_with(start), "{text}");
        }
    }
    let seen = me(&setup);
    let changed = ToEngine::LoginChanged(Service::Github);
    send(&mut client, changed).await;
    let deed = deeds().remove(0);
    let text = text(answer_to(&mut client, Some(seen), deed).await);
    assert!(text.contains("doesn't know yet who is logged in"), "{text}");
}

/// The first open remark of a person in the demo.
fn open_remark(setup: &Setup) -> (PrId, RemarkId) {
    let now = setup.now();
    let mut remarks = now.prs.iter().flat_map(|pr| {
        let remarks = pr.remarks.iter().flatten();
        remarks.map(|remark| (pr.id.clone(), remark))
    });
    let found = remarks.find(|(_, remark)| remark.open && !remark.from_ai);
    let (pr, remark) = found.expect("one in the demo");
    (pr, remark.id.clone())
}

fn is_open(setup: &Setup, id: &RemarkId) -> bool {
    let now = setup.now();
    let mut remarks = now.prs.iter().flat_map(|pr| pr.remarks.iter().flatten());
    remarks.find(|remark| remark.id == *id).expect("known").open
}

#[tokio::test(start_paused = true)]
async fn whoever_reads_the_talk_sees_the_own_answer() {
    let setup = Setup::synced().await;
    let (mut client, _served) = setup.connect(1 << 20).await;
    let at = Subject::Talk(open_remark(&setup).0);
    let content = setup.jira.demo.github.look(&at).await.expect("a talk");
    let Content::Talk(mut talk) = content else {
        panic!("no talk");
    };
    talk.threads.truncate(1);
    talk.threads[0].remarks.truncate(1);
    let remark = &mut talk.threads[0].remarks[0];
    remark.id = RemarkId("AI_1".into());
    (remark.from_ai, remark.answer) = (true, None);
    *setup.jira.large_look.lock().expect("lock") = Some(Content::Talk(talk));
    let Subject::Talk(pr) = at.clone() else {
        panic!("no talk");
    };
    let answer = Answered::Rejected("We need it.".into());
    let deed = Deed::Answer {
        pr,
        remark: RemarkId("AI_1".into()),
        answer: answer.clone(),
        edited: None,
    };

    let outcome = answer_to(&mut client, Some(me(&setup)), deed).await;

    assert_eq!(outcome, ActionOutcome::Done(String::new()));
    setup.jira.looks.add_permits(1);
    let talk = setup.server.engine.look_at(at).await.expect("a talk");
    let Content::Talk(talk) = *talk else {
        panic!("no talk");
    };
    assert_eq!(talk.threads[0].remarks[0].answer, Some(answer));
}

#[tokio::test(start_paused = true)]
async fn a_remark_of_a_person_is_not_settled_here() {
    let setup = Setup::synced().await;
    let (mut client, _served) = setup.connect(1 << 20).await;
    let (pr, remark) = open_remark(&setup);
    let deed = Deed::Answer {
        pr,
        remark: remark.clone(),
        answer: Answered::Rejected("We need it.".into()),
        edited: None,
    };

    let text = text(answer_to(&mut client, Some(me(&setup)), deed).await);

    let expected = "Nothing was changed. A person wrote this. \
                    Answer it, or mark it as seen.";
    assert_eq!(text, expected);
    assert!(is_open(&setup, &remark));
}

#[tokio::test(start_paused = true)]
async fn a_remark_of_a_person_can_be_marked_as_seen() {
    let setup = Setup::synced().await;
    let (mut client, _served) = setup.connect(1 << 20).await;
    let (pr, remark) = open_remark(&setup);
    let clean = |setup: &Setup| {
        let now = setup.now();
        let clean = now.prs.iter().map(|pr| pr.clean.clone());
        clean.collect::<Vec<_>>()
    };
    let before = clean(&setup);
    let deed = Deed::Answer {
        pr: pr.clone(),
        remark: remark.clone(),
        answer: Answered::Seen,
        edited: None,
    };

    let outcome = answer_to(&mut client, Some(me(&setup)), deed).await;

    assert_eq!(outcome, ActionOutcome::Done(String::new()));
    assert!(!is_open(&setup, &remark));
    assert_eq!(clean(&setup), before);
    setup.jira.looks.add_permits(1);
    let talk = setup.server.engine.look_at(Subject::Talk(pr)).await;
    let Content::Talk(talk) = *talk.expect("a talk") else {
        panic!("no talk");
    };
    let mut remarks = talk.threads.iter().flat_map(|thread| &thread.remarks);
    let known = remarks.find(|known| known.id == remark).expect("known");
    assert_eq!(known.answer, Some(Answered::Seen));
    assert!(known.is_settled());
}

#[tokio::test(start_paused = true)]
async fn github_is_asked_for_what_is_on_a_screen() {
    let setup = Setup::synced().await;
    let first = setup.jira.github_asked();
    assert!(!first.watched && first.whole, "{first:?}");

    let (mut client, served) = setup.connect(1 << 20).await;
    let item = Some(ItemRef::Run(1));
    send(&mut client, ToEngine::OnScreen(item.clone())).await;
    // Its answer shows that the message before it was read too.
    send(&mut client, act(1, rank_last())).await;
    outcome(&mut client, 1).await;
    setup.server.engine.sync().await;
    let ask = setup.jira.github_asked();
    assert_eq!((ask.watched, ask.on_screen, ask.whole), (true, item, false));

    drop(client);
    served.await.expect("no panic").ok();
    setup.server.engine.sync().await;
    let ask = setup.jira.github_asked();
    assert_eq!((ask.watched, ask.on_screen), (false, None));
}
