//! Comments and logged time in the demo.

use jiff::Timestamp;
use serde_json::{Value, json};
use uuid::Uuid;

use super::data;
use crate::domain::{PostForm, PostKind, RichComment, StoryDetails, StoryKey, WorkDay};
use crate::jira::{adf, opened, post_text};
use crate::ports::{LostPost, NewPost, NotPosted, OpenPost, PortError, Posted};

/// Whose first answer gets lost, although the comment arrives.
const LOSES_AN_ANSWER: &str = "PAY-148";
/// Where somebody changes a comment while the user edits it, once.
const IS_CHANGED_MEANWHILE: &str = "PAY-139";
const ADDED: &str = "Sorry, I meant the other way round.";
const GONE: &str = "This comment was deleted.";

/// A comment that isn't part of the sample data, or that is different by now.
struct Said {
    key: StoryKey,
    comment: RichComment,
    body: Value,
}

/// What was written in the demo so far.
#[derive(Default)]
pub(super) struct Posts {
    said: Vec<Said>,
    marks: Vec<Uuid>,
    has_lost: bool,
    has_changed: bool,
}

impl Posts {
    /// The story with all that was written since.
    pub fn over(&self, details: StoryDetails) -> StoryDetails {
        let mut comments = details.comments;
        for said in self.said.iter().filter(|said| said.key == details.key) {
            let mut old = comments.iter_mut();
            match old.find(|comment| comment.id == said.comment.id) {
                Some(old) => *old = said.comment.clone(),
                None => comments.push(said.comment.clone()),
            }
        }
        StoryDetails {
            comment_total: comments.len() as u64,
            comments,
            ..details
        }
    }

    pub fn open(&self, story: &StoryDetails, kind: &PostKind) -> Result<OpenPost, PortError> {
        let refused = PortError::Refused;
        let other = match kind {
            PostKind::Reply(id) | PostKind::Edit(id) => Some(find(story, id)?),
            PostKind::Comment | PostKind::Time => None,
        };
        let is_edit = matches!(kind, PostKind::Edit(_));
        let edited = other.filter(|_| is_edit);
        if edited.is_some_and(|comment| comment.author != data::me()) {
            return Err(refused("You can only edit your own comments.".into()));
        }
        let edited = edited.map(|comment| opened(&self.body(&story.key, comment)));
        Ok(OpenPost {
            form: PostForm {
                audience: other.and_then(|comment| comment.audience.clone()),
                knows_readers: true,
                people: data::people().into(),
                answered: other.filter(|_| !is_edit).cloned(),
                day: (*kind == PostKind::Time).then_some(WorkDay {
                    day: 8 * 60,
                    week: 5 * 8 * 60,
                }),
                notes: Vec::new(),
            },
            opened: edited.transpose().map_err(refused)?,
            is_gone: false,
        })
    }

    pub fn post(&mut self, story: &StoryDetails, post: &NewPost) -> Result<Posted, NotPosted> {
        let refused = PortError::Refused;
        let (mark, body, old) = match post {
            NewPost::Time(entry) => {
                if !entry.text.trim().is_empty() {
                    post_text(&entry.text, &entry.people, None).map_err(refused)?;
                }
                self.marks.push(entry.mark);
                return Ok(Posted::AsSaid);
            }
            NewPost::Comment(new) => {
                let text = post_text(&new.text, &new.people, None).map_err(refused)?;
                (new.mark, text.body, None)
            }
            NewPost::Edit(edit) => {
                let comment = find(story, &edit.comment)?;
                self.change_meanwhile(&story.key, comment);
                let now = self.body(&story.key, comment);
                if now != edit.opened {
                    let now = opened(&now).map_err(refused)?;
                    return Err(NotPosted::Changed(now));
                }
                let text = post_text(&edit.text, &edit.people, Some(&edit.opened));
                (edit.mark, text.map_err(refused)?.body, Some(comment))
            }
        };
        let comment = match (old, post) {
            (Some(old), _) => old.clone(),
            (None, NewPost::Comment(new)) => RichComment {
                id: (1000 + self.said.len()).to_string(),
                author: data::me(),
                at: Timestamp::now(),
                text: Vec::new(),
                audience: new.audience.clone(),
            },
            (None, _) => return Err(refused(GONE.into()).into()),
        };
        self.say(&story.key, comment, body);
        self.marks.push(mark);
        if story.key.0 == LOSES_AN_ANSWER && !self.has_lost {
            self.has_lost = true;
            let why = "The demo lost this answer on purpose.";
            return Err(PortError::NoAnswer(why.into()).into());
        }
        Ok(Posted::AsSaid)
    }

    pub fn has(&self, lost: &LostPost) -> bool {
        self.marks.contains(&lost.mark)
    }

    fn say(&mut self, key: &StoryKey, comment: RichComment, body: Value) {
        self.said
            .retain(|said| said.key != *key || said.comment.id != comment.id);
        self.said.push(Said {
            key: key.clone(),
            comment: RichComment {
                text: adf::read(&body),
                ..comment
            },
            body,
        });
    }

    /// As if the user had written this in the browser.
    fn change_meanwhile(&mut self, key: &StoryKey, comment: &RichComment) {
        if key.0 != IS_CHANGED_MEANWHILE || self.has_changed {
            return;
        }
        self.has_changed = true;
        let mut body = self.body(key, comment);
        if let Some(content) = body["content"].as_array_mut() {
            content.push(paragraph(ADDED));
        }
        self.say(key, comment.clone(), body);
    }

    /// As Jira keeps it. The comments of the sample data are plain text.
    fn body(&self, key: &StoryKey, comment: &RichComment) -> Value {
        let mut said = self.said.iter();
        let said = said.find(|said| said.key == *key && said.comment.id == comment.id);
        said.map_or_else(
            || {
                let text = crate::domain::plain(&comment.text);
                json!({"type": "doc", "version": 1, "content": [paragraph(&text)]})
            },
            |said| said.body.clone(),
        )
    }
}

fn paragraph(text: &str) -> Value {
    json!({"type": "paragraph", "content": [{"type": "text", "text": text}]})
}

fn find<'a>(story: &'a StoryDetails, id: &str) -> Result<&'a RichComment, PortError> {
    let mut comments = story.comments.iter();
    let found = comments.find(|comment| comment.id == id);
    found.ok_or_else(|| PortError::Refused(GONE.into()))
}
