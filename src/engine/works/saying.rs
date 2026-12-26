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

#[cfg(test)]
mod tests {
    use super::*;

    /// A build is not repeated only because its text is strange.
    #[test]
    fn whatever_can_be_read_of_the_words_is_taken() {
        let answer = json!({ "pull_request": {
            "title": "  Add a form \n",
            "summary": 5,
            "sections": [
                { "heading": "Why", "text": "It was missing." },
                { "heading": "How", "text": " " },
                { "heading": "What" },
                "nothing",
            ],
        } });
        let saying = Saying::read(&answer).expect("words");
        assert_eq!(saying.title.as_deref(), Some("Add a form"));
        assert_eq!(saying.summary, None);
        assert_eq!(saying.sections().len(), 1);

        for nothing in [
            json!({}),
            json!({ "pull_request": "Add a form" }),
            json!({ "pull_request": { "title": "", "sections": [] } }),
        ] {
            assert!(Saying::read(&nothing).is_none(), "{nothing}");
        }
    }

    #[test]
    fn words_without_an_end_are_cut() {
        let long = "é".repeat(MOST_TEXT + 5);
        let section = json!({ "heading": long, "text": long });
        let sections = vec![section; MOST_SECTIONS + 1];
        let answer = json!({ "pull_request":
            { "title": long, "summary": long, "sections": sections } });
        let saying = Saying::read(&answer).expect("words");
        let size = |text: &str| text.chars().count();
        assert_eq!(saying.title.as_deref().map(size), Some(MOST_TITLE));
        assert_eq!(saying.summary.as_deref().map(size), Some(MOST_TEXT));
        assert_eq!(saying.sections.len(), MOST_SECTIONS);
        let (heading, text) = &saying.sections[0];
        assert_eq!((size(heading), size(text)), (MOST_TITLE, MOST_TEXT));
    }

    #[test]
    fn a_note_that_nobody_can_read_says_nothing() {
        let answer = json!({ "pull_request": { "title": "Add a form" } });
        let note = Saying::read(&answer).expect("words").note();
        let of = |note: Note| {
            Saying::of(&Loaded {
                items: vec![note],
                problems: Vec::new(),
            })
            .title
        };
        assert_eq!(of(note.clone()).as_deref(), Some("Add a form"));
        assert_eq!(
            of(Note {
                version: VERSION + 1,
                ..note.clone()
            }),
            None
        );
        assert_eq!(
            of(Note {
                json: json!([1]),
                ..note
            }),
            None
        );
    }
}
