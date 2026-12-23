//! New stories over the connection.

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

#[tokio::test(start_paused = true)]
async fn a_client_gets_an_answer_to_each_question_about_a_new_story() {
    let setup = Setup::synced().await;
    let (mut client, _served) = setup.connect(1 << 20).await;
    let start = |ask| ToEngine::NewStory {
        ask,
        account: None,
        request: Box::new(StoryRequest::Start { sprint: Some(43) }),
    };

    send(&mut client, start(1)).await;
    let nowhere = "Stories can't be written here.".to_string();
    assert_eq!(told(&mut client).await, (1, StoryAnswer::Failed(nowhere)));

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
    send(&mut client, start(2)).await;
    let (2, StoryAnswer::Page(page)) = told(&mut client).await else {
        panic!("a page")
    };
    assert_eq!(page.input.sprint, Some(43));
    assert_eq!(page.form.project, "PAY");
}
