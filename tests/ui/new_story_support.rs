//! A form for a new story, and stories that Jira doesn't have yet.

use cruisectl::domain::{
    Choice, FormField, FormKind, Snapshot, StoryAnswer, StoryForm, StoryInput, StoryPage,
    StoryRequest, Unsaved, UnsavedStage,
};
use cruisectl::protocol::{ToEngine, ToUi};
use cruisectl::ui::app::Effect;
use cruisectl::ui::editor::Edited;
use jiff::SignedDuration;
use uuid::Uuid;

use super::support::*;

pub const SIZES: [(u16, u16); 2] = [(80, 24), (160, 45)];
pub const TEXT: &str =
    "## Why\n\nShops really want it.\n\n## Acceptance criteria\n\n- [ ] It works\n";
pub const ID: Uuid = Uuid::from_u128(7);
pub const VERSION: Uuid = Uuid::from_u128(70);

pub fn page() -> StoryPage {
    let options = ["High", "Low"].map(|name| Choice {
        via: name.to_lowercase(),
        label: name.into(),
    });
    let field = |id: &str, name: &str, kind, is_required| FormField {
        id: id.into(),
        name: name.into(),
        kind,
        is_required,
    };
    let form = StoryForm {
        project: "PAY".into(),
        kinds: vec!["Story".into(), "Bug".into()],
        kind: "Story".into(),
        fields: vec![
            field("priority", "Priority", FormKind::One(options.into()), true),
            field("due", "Due date", FormKind::Date, false),
        ],
        cannot: Vec::new(),
        text: None,
        has_estimate: true,
    };
    let input = StoryInput {
        project: "PAY".into(),
        kind: "Story".into(),
        text: TEXT.into(),
        ..StoryInput::default()
    };
    StoryPage {
        id: ID,
        version: VERSION,
        form,
        input,
        notes: Vec::new(),
        found: None,
        edit: None,
    }
}

pub fn answer(ui: &mut Ui, ask: u64, answer: StoryAnswer) {
    ui.app.on_message(ToUi::NewStory { ask, answer });
}

/// The only question to the engine, with its number.
pub fn asked(effects: &[Effect]) -> (u64, StoryRequest) {
    match effects {
        [Effect::Send(ToEngine::NewStory { ask, request, .. })] => (*ask, (**request).clone()),
        other => panic!("one question, not {other:?}"),
    }
}

/// The engine has saved what this question had.
pub fn kept(ui: &mut Ui, ask: u64) {
    let answered = StoryAnswer::Kept {
        id: ID,
        remarks: Vec::new(),
        moved: None,
    };
    answer(ui, ask, answered);
}

/// The same for a new story. The engine shows a draft before it says that it is
/// saved.
pub fn kept_and_shown(ui: &mut Ui, ask: u64) {
    show(ui, &[(7, None, UnsavedStage::Writing)]);
    kept(ui, ask);
}

/// The backlog with an empty form over it, and the cursor in the title.
pub fn form_with(page: StoryPage) -> Ui {
    let mut ui = Ui::demo();
    ui.command(":backlog");
    let (ask, request) = asked(&ui.keys("w"));
    assert_eq!(request, StoryRequest::Start { sprint: None });
    assert!(ui.shows("Asking Jira what a new story needs"));
    answer(&mut ui, ask, StoryAnswer::Page(Box::new(page)));
    ui
}

pub fn form() -> Ui {
    form_with(page())
}

/// The user's editor ended as it should.
pub fn edited(text: &str) -> Edited {
    Edited {
        text: Some(text.into()),
        ..Edited::default()
    }
}

/// What the app saves by itself.
pub fn tick(ui: &mut Ui, seconds: i64) -> Vec<Effect> {
    ui.app.on_tick(now() + SignedDuration::from_secs(seconds))
}

pub fn typed(effects: &[Effect]) -> StoryInput {
    match asked(effects).1 {
        StoryRequest::Keep { input, .. } | StoryRequest::Send { input, .. } => input,
        other => panic!("something typed, not {other:?}"),
    }
}

pub fn show(ui: &mut Ui, stages: &[(u128, Option<u64>, UnsavedStage)]) {
    let data = unsaved(stages);
    ui.app.on_message(ToUi::Snapshot(Box::new(data)));
}

pub fn unsaved(stages: &[(u128, Option<u64>, UnsavedStage)]) -> Snapshot {
    let story = |(id, sprint, stage): &(u128, Option<u64>, UnsavedStage)| Unsaved {
        id: Uuid::from_u128(*id),
        project: "PAY".into(),
        kind: "Story".into(),
        title: "Pay by card".into(),
        sprint: *sprint,
        estimate: Some(3.0),
        stage: stage.clone(),
        is_on_disk: true,
        sought_until: None,
    };
    let mut data = snapshot();
    data.unsaved = stages.iter().map(story).collect();
    data
}
