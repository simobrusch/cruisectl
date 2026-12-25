//! An engine with changes of stories on its disk.

use std::path::PathBuf;

use crate::domain::{
    ESTIMATE, EditStage, Story, StoryAnswer, StoryChange, StoryInput, StoryPage, StoryRequest,
    Typing,
};
use crate::engine::Desk;
use crate::engine::Engine;
use crate::engine::core::tests::create::support::drafts;
use crate::engine::core::tests::{Setup, key, open_store, synced_engine};
use crate::story_draft::{EditedText, StoryEdit};

pub const KEY: &str = "PAY-157";

pub struct Editor {
    pub t: Setup,
}

pub async fn editor() -> Editor {
    let t = synced_engine().await;
    let desk = Desk::new(drafts(&t.dir), None);
    t.engine.keep_drafts(desk).await;
    Editor { t }
}

impl Editor {
    pub async fn ask(&self, request: StoryRequest) -> StoryAnswer {
        let answer = self.unseen(request).await;
        let notice = match &answer {
            StoryAnswer::Replaced(notice) => Some(notice),
            StoryAnswer::Partly { replaced, .. } => replaced.as_ref(),
            _ => None,
        };
        if let Some(notice) = notice {
            let shown = StoryRequest::Shown { notice: notice.id };
            assert_eq!(self.unseen(shown).await, done(""));
        }
        answer
    }

    /// The window is gone before the answer.
    pub async fn unseen(&self, request: StoryRequest) -> StoryAnswer {
        let answer = self.t.engine.story(self.t.me, None, request).await;
        self.t.engine.saved().await;
        answer
    }

    pub async fn open_key(&self, name: &str) -> StoryPage {
        match self.ask(StoryRequest::Edit { key: key(name) }).await {
            StoryAnswer::Page(page) => *page,
            other => panic!("a page, not {other:?}"),
        }
    }

    pub async fn open(&self) -> StoryPage {
        self.open_key(KEY).await
    }

    /// The form with another title.
    pub async fn titled(&self, title: &str) -> StoryPage {
        let mut page = self.open().await;
        page.input.title = title.into();
        page
    }

    pub async fn send(&self, page: &StoryPage) -> StoryAnswer {
        self.ask(send(page, false)).await
    }

    /// Somebody else changes the story in Jira.
    pub async fn elsewhere(&self, change: impl FnOnce(&mut StoryInput)) {
        let jira = &self.t.fake.world.jira;
        let story = jira.open_story(&key(KEY)).await.expect("a story");
        let mut input = story.input();
        change(&mut input);
        let (before, after) = story.changes(&input);
        assert!(after.contains_key(ESTIMATE) || !after.is_empty());
        let change = StoryChange {
            id: story.id,
            key: story.key,
            before,
            after,
            replaces: [].into(),
            drops: Vec::new(),
            exact: false,
            mark: None,
        };
        jira.edit_story(&change).await.expect("changed");
    }

    pub async fn jira(&self, name: &str) -> Story {
        let stories = self.t.fake.stories().await;
        let story = stories.into_iter().find(|story| story.key == key(name));
        story.expect("a story")
    }

    /// The user saves this text in their editor, and the window is killed.
    pub fn left_in_editor(&self, page: &StoryPage, text: &str) -> PathBuf {
        let about = EditedText {
            draft: page.id,
            account: None,
            edits: page.edit.as_ref().map(|edit| edit.key.clone()),
            field: None,
            input: page.input.clone(),
        };
        let store = drafts(&self.t.dir);
        let file = store.editing().lend(&about, "old").expect("a file");
        std::fs::write(file.path(), text).expect("written");
        file.path().to_path_buf()
    }

    /// The engine ends without a word, and another one starts.
    pub async fn restarted(self) -> Self {
        self.t.engine.give_up_running();
        let engine = Engine::new(self.t.fake.ports(), open_store(&self.t.dir), true);
        let t = Setup { engine, ..self.t };
        t.engine.sync().await;
        let desk = Desk::new(drafts(&t.dir), None);
        t.engine.keep_drafts(desk).await;
        Self { t }
    }

    pub fn stages(&self) -> Vec<EditStage> {
        self.t.now().edits.iter().map(|edit| edit.stage).collect()
    }

    /// Whether the snapshot calls them safe.
    pub fn are_on_disk(&self) -> Vec<bool> {
        let now = self.t.now();
        now.edits.iter().map(|edit| edit.is_on_disk).collect()
    }

    pub fn on_disk(&self) -> Vec<StoryEdit> {
        let (edits, problems) = drafts(&self.t.dir).edits().all();
        assert_eq!(problems, Vec::<String>::new());
        edits
    }

    pub fn titles_on_disk(&self) -> Vec<String> {
        let mut titles: Vec<_> = self.on_disk().into_iter().map(|x| x.input.title).collect();
        titles.sort();
        titles
    }

    pub fn count(&self, what: &str) -> usize {
        let calls = self.t.fake.calls();
        calls.iter().filter(|call| call.starts_with(what)).count()
    }

    /// Nothing can be saved until this file is gone.
    pub fn break_disk(&self) -> PathBuf {
        let folder = drafts(&self.t.dir).edits().folder().to_path_buf();
        std::fs::remove_dir_all(&folder).expect("there");
        std::fs::write(&folder, "no folder").expect("written");
        folder
    }
}

pub fn typing(page: &StoryPage) -> Typing {
    Typing {
        seen: vec![page.version],
        now: page.version,
        edited: Vec::new(),
        edits: page.edit.as_ref().map(|edit| edit.key.clone()),
    }
}

pub fn keep(page: &StoryPage) -> StoryRequest {
    StoryRequest::Keep {
        id: page.id,
        typing: typing(page),
        input: page.input.clone(),
    }
}

pub fn send(page: &StoryPage, confirmed: bool) -> StoryRequest {
    StoryRequest::Send {
        id: page.id,
        typing: typing(page),
        input: page.input.clone(),
        agreed: false,
        confirmed,
    }
}

/// As from the form.
pub fn throw_away(page: &StoryPage) -> StoryRequest {
    StoryRequest::Drop {
        id: page.id,
        seen: Some(vec![page.version]),
        known: None,
        texts: Vec::new(),
    }
}

/// The form after this answer, as the window goes on with it.
pub fn followed(page: &StoryPage, answer: StoryAnswer) -> StoryPage {
    match answer {
        StoryAnswer::NotSent { id, .. } => StoryPage { id, ..page.clone() },
        StoryAnswer::Page(page) | StoryAnswer::Partly { page, .. } => *page,
        other => panic!("the form stays open, not {other:?}"),
    }
}

pub fn done(text: &str) -> StoryAnswer {
    StoryAnswer::Done(text.into())
}

pub fn not_sent(page: &StoryPage, why: &str) -> StoryAnswer {
    StoryAnswer::NotSent {
        id: page.id,
        why: why.into(),
    }
}
