//! The engine with the real client, against a small Jira.

use std::sync::Arc;

use serde_json::{Value, json};

use super::*;
use crate::domain::{StoryPage, StoryRequest, TEXT};
use crate::engine::Desk;
use crate::engine::core::tests::create::support::drafts;
use crate::jira::JiraCloud;
use crate::jira::fake::data::Data;
use crate::jira::fake::{Fake as Server, Reply as Answer, cloud};
use crate::ports::Ports;

const POINTS: &str = "customfield_10016";

pub struct Office {
    pub e: Editor,
    pub server: Server,
    jira: Arc<JiraCloud>,
}

fn paragraph(text: &str) -> Value {
    json!({"type": "paragraph", "content": [{"type": "text", "text": text}]})
}

pub fn document(texts: &[&str]) -> Value {
    let blocks: Vec<Value> = texts.iter().map(|text| paragraph(text)).collect();
    json!({"type": "doc", "version": 1, "content": blocks})
}

pub async fn office(texts: &[&str]) -> Office {
    let mut data = Data::scrum();
    data.set(1, TEXT, document(texts));
    let (server, jira) = cloud(data);
    let jira = Arc::new(jira);
    let t = started(new_engine(), &jira).await;
    Office {
        e: Editor { t },
        server,
        jira,
    }
}

async fn started(t: Setup, jira: &Arc<JiraCloud>) -> Setup {
    let ports = Ports {
        jira: jira.clone(),
        ..t.fake.ports()
    };
    let engine = Engine::with_pause(ports, open_store(&t.dir), true, Duration::ZERO);
    let t = Setup { engine, ..t };
    t.engine.sync().await;
    t.engine.keep_drafts(Desk::new(drafts(&t.dir), None)).await;
    t
}

impl Office {
    /// The engine ends without a word, and another one starts.
    pub async fn restarted(self) -> Self {
        self.e.t.engine.give_up_running();
        let t = started(self.e.t, &self.jira).await;
        Self {
            e: Editor { t },
            ..self
        }
    }

    pub async fn open(&self) -> StoryPage {
        self.e.open_key("PAY-1").await
    }

    pub async fn ask(&self, request: StoryRequest) -> StoryAnswer {
        self.e.ask(request).await
    }

    /// The window is gone before the answer.
    pub async fn unseen(&self, request: StoryRequest) -> StoryAnswer {
        self.e.unseen(request).await
    }

    /// The paragraphs that Jira has.
    pub fn texts(&self) -> Vec<String> {
        let document = self.server.edit(|data| data.issue(1).fields[TEXT].clone());
        let blocks = document["content"].as_array().into_iter().flatten();
        let text = |block: &Value| block["content"][0]["text"].as_str().map(String::from);
        blocks.filter_map(text).collect()
    }
}

#[tokio::test(start_paused = true)]
async fn a_paragraph_of_a_colleague_survives_a_refused_estimate() {
    let o = office(&["One", "Two", "Three"]).await;
    o.server.edit(|data| {
        data.hide(POINTS);
        let path = "/rest/agile/1.0/issue/10001/estimation";
        data.once(path, Answer::error(400, "No."));
    });
    let mut page = o.open().await;
    page.input.text = "One of mine\n\nTwo\n\nThree".into();
    page.input.estimate = Some(8.0);
    let theirs = document(&["One", "Two", "Three", "Four of Lena"]);
    o.server.edit(|data| data.lena_writes(1, TEXT, theirs));

    let answer = o.ask(send(&page, false)).await;
    let merged = ["One of mine", "Two", "Three", "Four of Lena"];
    assert_eq!(o.texts(), merged);

    let mut page = followed(&page, answer);
    page.input.text = page.input.text.replace("Three", "Three of mine");
    o.ask(send(&page, false)).await;
    let merged = ["One of mine", "Two", "Three of mine", "Four of Lena"];
    assert_eq!(o.texts(), merged);
}
