//! What the agent that writes a change says about it. Its pull request and its commits get
//! it, so nothing here is trusted: whoever uses it has to make it harmless first.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::domain::pr_text::Section;
use crate::store::{Loaded, Note};

/// There is only one for each work: the last one counts.
const ID: &str = "agent-text";
const VERSION: u32 = 1;
/// In characters. Whoever writes the text cuts it again, but the database shouldn't keep
/// more than anybody reads.
const MOST_TITLE: usize = 300;
const MOST_TEXT: usize = 10_000;
const MOST_SECTIONS: usize = 40;

/// The part of an answer about the pull request.
pub(super) const TASK: &str = "`pull_request`: what colleagues read about the whole change since \
    the branch began, not only about this step. Strangers may read it too. So write what you \
    changed in your own words, and never name the story, its title or its key, a person, a \
    folder of this computer, a link, or anything that is confidential.\n\
    - `title`: the change in one line with at most 70 characters, like \"Add a form for cards\".\n\
    - `summary`: in a few short sentences what is different now, and what a reviewer should look \
    at. Say it plainly if something is missing or uncertain. Claim nothing that you haven't seen.\n\
    - `sections`: the words for the headings in `template_headings`, if there are any. Take only \
    those for which you know something true, each with its `heading` as it is there. Tick no \
    boxes.\n\n";

#[derive(Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(super) struct Saying {
    pub title: Option<String>,
    pub summary: Option<String>,
    #[serde(default)]
    sections: Vec<(String, String)>,
}

impl Saying {
    /// `None` if the answer has nothing about it. What was said before stays then.
    pub fn read(answer: &Value) -> Option<Self> {
        let said = &answer["pull_request"];
        let sections = said["sections"].as_array().into_iter().flatten();
        let sections = sections.filter_map(|section| {
            let heading = text(&section["heading"], MOST_TITLE)?;
            Some((heading, text(&section["text"], MOST_TEXT)?))
        });
        let saying = Self {
            title: text(&said["title"], MOST_TITLE),
            summary: text(&said["summary"], MOST_TEXT),
            sections: sections.take(MOST_SECTIONS).collect(),
        };
        (saying != Self::default()).then_some(saying)
    }

    pub fn note(&self) -> Note {
        Note {
            id: ID.into(),
            version: VERSION,
            json: json!(self),
        }
    }

    /// Without it, the texts have only what cruisectl knows, and don't look as if the agent
    /// had said something else.
    pub fn of(notes: &Loaded<Note>) -> Self {
        let mut notes = notes.items.iter();
        let note = notes.find(|note| note.id == ID && note.version == VERSION);
        let saying = note.and_then(|note| serde_json::from_value(note.json.clone()).ok());
        saying.unwrap_or_default()
    }

    /// With each of its texts changed by this.
    pub fn map(self, change: impl Fn(&str) -> String) -> Self {
        let sections = self.sections.iter();
        Self {
            title: self.title.as_deref().map(&change),
            summary: self.summary.as_deref().map(&change),
            sections: sections
                .map(|(heading, text)| (heading.clone(), change(text)))
                .collect(),
        }
    }

    pub fn sections(&self) -> Vec<Section> {
        let sections = self.sections.iter().map(|(heading, text)| Section {
            heading: heading.clone(),
            text: text.clone(),
        });
        sections.collect()
    }
}

fn text(value: &Value, most: usize) -> Option<String> {
    let text = value.as_str()?.trim();
    (!text.is_empty()).then(|| text.chars().take(most).collect())
}

/// The form of `pull_request`.
pub(super) fn shape() -> Value {
    let text = json!({ "type": "string" });
    json!({
        "type": "object",
        "properties": {
            "title": text,
            "summary": text,
            "sections": {
                "type": "array",
                "items": {
                    "type": "object",
                    "properties": { "heading": text, "text": text },
                    "required": ["heading", "text"],
                    "additionalProperties": false,
                },
            },
        },
        "required": ["title", "summary", "sections"],
        "additionalProperties": false,
    })
}
