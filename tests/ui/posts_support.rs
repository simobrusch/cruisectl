//! A story with comments, and the form for one.

use cruisectl::domain::*;
use cruisectl::protocol::{ToEngine, ToUi};
use cruisectl::ui::app::Effect;
use jiff::SignedDuration;
use uuid::Uuid;

use super::reading::{paragraph, reading, whole};
use super::support::*;

pub const ID: Uuid = Uuid::from_u128(5);
pub const VERSION: Uuid = Uuid::from_u128(50);
pub const AGREE: Uuid = Uuid::from_u128(500);

pub fn developers() -> Audience {
    Audience {
        kind: AudienceKind::Role,
        id: Some("10".into()),
        name: "Developers".into(),
    }
}

fn comment(id: &str, author: Person, text: &str) -> RichComment {
    RichComment {
        id: id.into(),
        author,
        at: now() - SignedDuration::from_hours(1),
        text: vec![paragraph(text)],
        audience: None,
    }
}

/// One comment of somebody else, and one of the user.
pub fn talk() -> StoryDetails {
    let lena = Person {
        id: "lena".into(),
        name: "Lena Brandt".into(),
    };
    let comments = vec![
        RichComment {
            audience: Some(developers()),
            ..comment("31", lena, "Does it work offline?")
        },
        comment("32", snapshot().me, "I will look."),
    ];
    StoryDetails {
        comment_total: 2,
        comments,
        description: vec![paragraph("Shops lose orders.")],
        ..whole(155)
    }
}

/// The text of PAY-142, high enough for all of it.
pub fn story_with(details: StoryDetails) -> Ui {
    let mut ui = reading(details);
    ui.size = (100, 60);
    ui
}

/// Moves the cursor to a row, as a click does.
pub fn at(ui: &mut Ui, text: &str) {
    ui.click(text);
}

pub fn page(kind: PostKind) -> PostPage {
    let people = ["Lena Brandt", "Jonas Weber", "Lea Marin"].map(|name| Person {
        id: name.to_lowercase(),
        name: name.into(),
    });
    PostPage {
        id: ID,
        key: StoryKey("PAY-142".into()),
        kind,
        version: VERSION,
        form: PostForm {
            people: people.into(),
            knows_readers: true,
            ..PostForm::default()
        },
        input: PostInput::default(),
        is_kept: false,
        may_be_there: false,
        found: None,
    }
}

pub fn answer(ui: &mut Ui, ask: u64, answer: PostAnswer) {
    ui.app.on_message(ToUi::Post { ask, answer });
}

/// The only question about a comment, with its number.
pub fn asked(effects: &[Effect]) -> (u64, PostRequest) {
    let mut posts = effects.iter().filter_map(|effect| match effect {
        Effect::Send(ToEngine::Post { ask, request, .. }) => Some((*ask, (**request).clone())),
        _ => None,
    });
    let first = posts.next().expect("a question about a comment");
    assert!(posts.next().is_none(), "one question");
    first
}

/// The engine has saved what this question had.
pub fn kept(ui: &mut Ui, ask: u64) {
    let moved = None;
    answer(ui, ask, PostAnswer::Kept { id: ID, moved });
}

/// The request to throw a comment away. What wasn't saved yet is saved before.
pub fn dropped(effects: &[Effect]) -> (u64, PostRequest) {
    let is_drop = |effect: &&Effect| match effect {
        Effect::Send(ToEngine::Post { request, .. }) => {
            matches!(**request, PostRequest::Drop { .. })
        }
        _ => false,
    };
    let last = effects.last().filter(is_drop).expect("it is thrown away");
    asked(std::slice::from_ref(last))
}

/// What was sent, or saved.
pub fn typed(effects: &[Effect]) -> TypedPost {
    match asked(effects).1 {
        PostRequest::Keep(post) | PostRequest::Send { post, .. } => post,
        other => panic!("something typed, not {other:?}"),
    }
}

pub fn form_with(page: PostPage) -> Ui {
    let mut ui = story_with(talk());
    let effects = ui.keys(if page.kind == PostKind::Time {
        "T"
    } else {
        "c"
    });
    let (ask, _) = asked(&effects);
    answer(&mut ui, ask, PostAnswer::Page(Box::new(page)));
    ui
}

/// An empty comment on PAY-142.
pub fn form() -> Ui {
    form_with(page(PostKind::Comment))
}

pub fn tick(ui: &mut Ui, seconds: i64) -> Vec<Effect> {
    ui.app.on_tick(now() + SignedDuration::from_secs(seconds))
}

/// The snapshot with one that isn't sent.
pub fn unsent(stage: PostStage) -> Snapshot {
    let mut data = snapshot();
    data.posts = vec![UnsentPost {
        id: ID,
        key: StoryKey("PAY-142".into()),
        kind: PostKind::Comment,
        start: "It works offline.".into(),
        stage,
        since: now(),
        is_on_disk: true,
    }];
    data
}

pub fn receive(ui: &mut Ui, snapshot: Snapshot) {
    ui.app.on_message(ToUi::Snapshot(Box::new(snapshot)));
}
