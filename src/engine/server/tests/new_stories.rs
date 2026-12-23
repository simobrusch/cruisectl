//! New stories over the connection.

use super::pace::{Syncing, in_seconds, jira_pauses, seconds};
use super::*;
use crate::domain::{StoryAnswer, StoryRequest};
use crate::engine::Desk;
use crate::paths::{Folders, Paths, Profile};
use crate::story_draft::DraftStore;

async fn told(client: &mut DuplexStream) -> (u64, StoryAnswer) {
    loop {
        match read(client).await.expect("should stay connected") {
            ToUi::NewStory { ask, answer } => return (ask, answer),
            ToUi::Bye => panic!("the engine stopped"),
            _ => {}
        }
    }
}

fn start(ask: u64) -> ToEngine {
    ToEngine::NewStory {
        ask,
        account: None,
        request: Box::new(StoryRequest::Start { sprint: Some(43) }),
    }
}

async fn keep_drafts(setup: &Setup) {
    let folder = |name: &str| setup.folder.path().join(name);
    let folders = Folders {
        config: folder("config"),
        data: folder("data"),
        runtime: None,
        temp: folder("temp"),
    };
    let paths = Paths::in_folders(&folders, 501, &Profile::demo());
    let desk = Desk::new(DraftStore::new(&paths), None);
    setup.server.engine.keep_drafts(desk).await;
}

#[tokio::test(start_paused = true)]
async fn a_client_gets_an_answer_to_each_question_about_a_new_story() {
    let setup = Setup::synced().await;
    let (mut client, _served) = setup.connect(1 << 20).await;

    send(&mut client, start(1)).await;
    let nowhere = "Stories can't be written here.".to_string();
    assert_eq!(told(&mut client).await, (1, StoryAnswer::Failed(nowhere)));

    keep_drafts(&setup).await;
    send(&mut client, start(2)).await;
    let (2, StoryAnswer::Page(page)) = told(&mut client).await else {
        panic!("a page")
    };
    assert_eq!(page.input.sprint, Some(43));
    assert_eq!(page.form.project, "PAY");
}

/// The user sees why there is no form, and nobody asks before that time.
#[tokio::test(start_paused = true)]
async fn a_form_that_jira_puts_off_stops_everything_for_a_while() {
    let mut syncing = Syncing::with(None).await;
    keep_drafts(&syncing.setup).await;
    let until = in_seconds(600);
    let busy = PortError::Busy { until };
    *syncing.setup.jira.form_error.lock().expect("lock") = Some(busy.clone());

    for ask in 1..=2 {
        send(&mut syncing.client, start(ask)).await;
        let answer = StoryAnswer::Failed(busy.to_string());
        assert_eq!(told(&mut syncing.client).await, (ask, answer));
    }

    let forms = syncing.setup.jira.forms.load(Ordering::SeqCst);
    assert_eq!(forms, 1, "one question");
    assert_eq!(syncing.now().pauses, jira_pauses(Some(until)));
    seconds(590).await;
    assert_eq!(syncing.setup.fetches(), 1);
    seconds(20).await;
    assert_eq!(syncing.setup.fetches(), 2);
}
