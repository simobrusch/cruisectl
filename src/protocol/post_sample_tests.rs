//! One value of every message about comments and logged time.

use uuid::Uuid;

use crate::domain::samples::{account, alex, at, audience, key};
use crate::domain::{
    FoundText, KnownText, PostAnswer, PostForm, PostInput, PostKind, PostNotice, PostPage,
    PostRequest, PostStage, TypedPost, Typing, UnsentPost, WorkDay,
};
use crate::protocol::{ToEngine, ToUi};

const ID: Uuid = Uuid::from_u128(1);

/// Fails to compile when a variant is added. Then add it to the sample too.
const _: fn(PostRequest, PostAnswer, PostStage, PostKind) = |request, answer, stage, kind| {
    match request {
        PostRequest::Start { .. }
        | PostRequest::Open { .. }
        | PostRequest::Keep(_)
        | PostRequest::Send { .. }
        | PostRequest::Drop { .. }
        | PostRequest::Shown { .. } => {}
    }
    match answer {
        PostAnswer::Page(_)
        | PostAnswer::Kept { .. }
        | PostAnswer::Ask { .. }
        | PostAnswer::NotSent { .. }
        | PostAnswer::WouldLose { .. }
        | PostAnswer::Done(_)
        | PostAnswer::Careful(_)
        | PostAnswer::Failed(_) => {}
    }
    match stage {
        PostStage::Writing
        | PostStage::Sending
        | PostStage::Unclear
        | PostStage::Unknown(_)
        | PostStage::Missing
        | PostStage::Refused(_)
        | PostStage::Arrived => {}
    }
    match kind {
        PostKind::Comment | PostKind::Reply(_) | PostKind::Edit(_) | PostKind::Time => {}
    }
};

fn kinds() -> [PostKind; 4] {
    [
        PostKind::Comment,
        PostKind::Reply("7".into()),
        PostKind::Edit("8".into()),
        PostKind::Time,
    ]
}

fn input() -> PostInput {
    PostInput {
        text: "@Alex Example, done.".into(),
        people: vec![alex()],
        spent: "1h 30m".into(),
        started: "2026-12-24 09:30".into(),
    }
}

fn typed() -> TypedPost {
    TypedPost {
        id: ID,
        key: key(),
        kind: PostKind::Comment,
        typing: Typing {
            seen: vec![Uuid::from_u128(2)],
            now: Uuid::from_u128(3),
            edited: vec![KnownText {
                file: Uuid::from_u128(4),
                version: 9,
            }],
            edits: None,
        },
        input: input(),
    }
}

pub fn unsent() -> Vec<UnsentPost> {
    let stages = [
        PostStage::Writing,
        PostStage::Sending,
        PostStage::Unclear,
        PostStage::Unknown("Busy.".into()),
        PostStage::Missing,
        PostStage::Refused("No.".into()),
        PostStage::Arrived,
    ];
    let post = |stage| UnsentPost {
        id: ID,
        key: key(),
        kind: PostKind::Comment,
        start: "Done.".into(),
        stage,
        since: at(7),
        is_on_disk: true,
    };
    stages.map(post).into()
}

pub fn to_engine() -> Vec<ToEngine> {
    let starts = kinds().map(|kind| PostRequest::Start { key: key(), kind });
    let others = [
        PostRequest::Open { id: ID },
        PostRequest::Keep(typed()),
        PostRequest::Send {
            post: typed(),
            agreed: Some(Uuid::from_u128(5)),
        },
        PostRequest::Drop {
            id: ID,
            seen: vec![Uuid::from_u128(2)],
            confirmed: true,
            texts: vec![KnownText {
                file: Uuid::from_u128(4),
                version: 7,
            }],
        },
        PostRequest::Shown { id: ID },
    ];
    let all = starts.into_iter().chain(others);
    all.map(|request| ToEngine::Post {
        ask: 1,
        account: Some(account()),
        request: Box::new(request),
    })
    .collect()
}

pub fn to_ui() -> Vec<ToUi> {
    let page = PostPage {
        id: ID,
        key: key(),
        kind: PostKind::Time,
        version: Uuid::from_u128(2),
        is_kept: true,
        may_be_there: true,
        form: PostForm {
            audience: Some(audience()),
            knows_readers: true,
            people: vec![alex()],
            answered: None,
            day: Some(WorkDay {
                day: 480,
                week: 2400,
            }),
            notes: vec!["Jira didn't say who is there.".into()],
        },
        input: input(),
        found: Some(FoundText {
            file: Uuid::from_u128(4),
            field: None,
            text: "Done.".into(),
        }),
    };
    let answers = [
        PostAnswer::Page(Box::new(page)),
        PostAnswer::Kept {
            id: ID,
            moved: Some("Moved.".into()),
        },
        PostAnswer::Ask {
            id: ID,
            question: "Send it?".into(),
            agree: Uuid::from_u128(5),
            audience: Some(audience()),
        },
        PostAnswer::NotSent {
            id: ID,
            why: "No.".into(),
        },
        PostAnswer::WouldLose {
            question: "Throw it away?".into(),
            yes: Box::new(PostRequest::Open { id: ID }),
        },
        PostAnswer::Done("Sent.".into()),
        PostAnswer::Careful(Box::new(PostNotice {
            id: ID,
            key: key(),
            comment: Some("10001".into()),
            text: "Look at it.".into(),
        })),
        PostAnswer::Failed("No.".into()),
    ];
    answers.map(|answer| ToUi::Post { ask: 1, answer }).into()
}
