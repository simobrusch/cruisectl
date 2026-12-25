//! What has to be right before something is sent, and what the user is asked.

use jiff::civil::DateTime;
use jiff::tz::TimeZone;
use jiff::{SignedDuration, Timestamp, ZonedDateTime};
use uuid::Uuid;

use super::desk::{Asked, DAY_AND_TIME};
use crate::clean::{clean, clean_lines};
use crate::domain::{
    PostForm, PostInput, PostKind, StoryKey, named, quoted, readers, work_minutes, work_time,
};
use crate::engine::text::Label;
use crate::jira::{PostText, post_text};
use crate::ports::{CommentEdit, NewComment, NewPost, OpenedComment, WorkEntry};
use crate::story_draft::PostDraft;

const EMPTY: &str = "There is nothing to send yet. Write something first.";
const TRIED: &str = "An earlier try didn't show up in Jira. If it still does, this is there twice.";
const FROM_BEFORE: &str = "The engine started anew since you opened this. If you have sent it \
                           already, this is there twice.";
const NOTHING_NEW: &str = "Nothing was changed, so nothing was sent.";

/// Nobody logs work of another age. A typing mistake such as 0026 does.
const PAST: SignedDuration = SignedDuration::from_hours(50 * 365 * 24);
const FUTURE: SignedDuration = SignedDuration::from_hours(366 * 24);

/// Something that Jira would take, as far as is known.
pub(super) struct Ready {
    pub post: NewPost,
    pub label: Label,
    text: Option<PostText>,
}

impl Ready {
    pub fn started(&self) -> Option<Timestamp> {
        match &self.post {
            NewPost::Time(entry) => Some(entry.started.timestamp()),
            NewPost::Comment(_) | NewPost::Edit(_) => None,
        }
    }
}

/// The error says what the user has to change.
pub(super) fn ready(draft: &PostDraft, form: &PostForm) -> Result<Ready, String> {
    let PostInput { text, people, .. } = &draft.input;
    let (key, mark) = (draft.key.clone(), draft.mark);
    let (text, people) = (text.trim().to_string(), people.clone());
    let is_time = draft.kind == PostKind::Time;
    if text.is_empty() && !is_time {
        return Err(EMPTY.into());
    }
    let before = draft.opened.as_ref();
    if before.is_some_and(|before| before.text.trim() == text) {
        return Err(NOTHING_NEW.into());
    }
    let written = (!text.is_empty()).then(|| post_text(&text, &people, before.map(|x| &x.body)));
    let written = written.transpose()?;
    let post = match &draft.kind {
        PostKind::Comment | PostKind::Reply(_) => NewPost::Comment(NewComment {
            key,
            mark,
            text,
            people,
            answers: match &draft.kind {
                PostKind::Reply(id) => Some(id.clone()),
                _ => None,
            },
            audience: draft.audience.clone(),
        }),
        PostKind::Edit(comment) => NewPost::Edit(CommentEdit {
            key,
            comment: comment.clone(),
            mark,
            text,
            people,
            audience: draft.audience.clone(),
            opened: before.map(|x| x.body.clone()).unwrap_or_default(),
        }),
        PostKind::Time => NewPost::Time(WorkEntry {
            key,
            mark,
            minutes: work_minutes(&draft.input.spent, form.day)?,
            started: begun(&draft.input.started)?,
            text,
            people,
        }),
    };
    Ok(Ready {
        label: label(&draft.key, &draft.kind, &post),
        post,
        text: written,
    })
}

/// The day and time in the user's time zone.
fn begun(typed: &str) -> Result<ZonedDateTime, String> {
    let odd = || {
        format!(
            "\"{}\" is no day and time. Write it like 2026-12-24 09:30.",
            typed.trim()
        )
    };
    let at = DateTime::strptime(DAY_AND_TIME, typed.trim()).map_err(|_| odd())?;
    let at = at.to_zoned_datetime(TimeZone::system());
    let at = at.map_err(|_| odd())?;
    let ahead = at.timestamp().duration_since(Timestamp::now());
    if ahead > FUTURE || ahead < -PAST {
        let typed = typed.trim();
        return Err(format!("{typed} is very far away. Check the year."));
    }
    Ok(at)
}

/// The log is kept, so it has none of the words.
fn label(key: &StoryKey, kind: &PostKind, post: &NewPost) -> Label {
    let time = match post {
        NewPost::Time(entry) => work_time(entry.minutes),
        NewPost::Comment(_) | NewPost::Edit(_) => String::new(),
    };
    let (what, done) = match kind {
        PostKind::Comment => ("comment".into(), format!("Your comment is on {key}.")),
        PostKind::Reply(_) => (
            "answer a comment".into(),
            format!("Your answer is on {key}."),
        ),
        PostKind::Edit(_) => (
            "edit a comment".into(),
            format!("Your comment on {key} is changed."),
        ),
        PostKind::Time => (format!("log {time}"), format!("Logged {time} on {key}.")),
    };
    Label {
        what,
        target: Some(key.to_string()),
        done,
    }
}

/// Why the user is asked, besides that nothing here can be undone.
#[derive(Clone, Default)]
pub struct Why {
    /// The comment changed in Jira to this.
    pub changed: Option<OpenedComment>,
    /// Others will see it than the last question said.
    pub has_other_readers: bool,
}

/// Everything the user should know before the whole team can read it.
pub(super) fn question(draft: &PostDraft, form: &PostForm, ready: &Ready, why: &Why) -> String {
    let key = &draft.key;
    let first = match &ready.post {
        NewPost::Time(entry) => format!(
            "Log {} on {key}, from {} on?",
            work_time(entry.minutes),
            entry.started.strftime(DAY_AND_TIME)
        ),
        NewPost::Edit(_) => format!("Change your comment on {key}?"),
        NewPost::Comment(NewComment {
            answers: Some(_), ..
        }) => match &form.answered {
            Some(other) => {
                let name = named(&clean(&other.author.name));
                format!("Send this answer to {name} on {key}?")
            }
            None => format!("Send this answer on {key}?"),
        },
        NewPost::Comment(_) => format!("Send this comment to {key}?"),
    };
    let mut lines = Vec::new();
    if !draft.tries.is_empty() {
        lines.push(TRIED.into());
    } else if draft.is_from_before && !matches!(draft.kind, PostKind::Edit(_)) {
        lines.push(FROM_BEFORE.into());
    }
    if let Some(now) = &why.changed {
        lines.push(both(&now.text, &draft.input.text));
    }
    lines.push(first);
    let begins = ready.started();
    if begins.is_some_and(|begins| begins > Timestamp::now()) {
        lines.push("This is in the future.".into());
    }
    if why.has_other_readers {
        lines.push("Who sees it is different now.".into());
    }
    lines.push(format!(
        "Who sees it: {}.",
        clean(&readers(draft.audience.as_ref()))
    ));
    if let Some(text) = &ready.text {
        if !text.mentions.is_empty() {
            lines.push(format!("Gets a message: {}.", names(&text.mentions)));
        }
        if !text.gone.is_empty() {
            lines.push(format!("You took this out: {}.", names(&text.gone)));
        }
    }
    lines.push(if draft.kind == PostKind::Time {
        "The remaining estimate goes down by the same time.".into()
    } else {
        "It can't be undone here.".into()
    });
    lines.join("\n")
}

/// Others chose them, so nothing in them can pass for a word of ours.
fn names(names: &[String]) -> String {
    let names: Vec<_> = names.iter().map(|name| named(&clean(name))).collect();
    names.join(", ")
}

/// Whole, since nobody knows where they differ. The question can be scrolled.
fn both(theirs: &str, ours: &str) -> String {
    let whole = |text: &str| quoted(&clean_lines(text.trim()));
    format!(
        "This comment changed in Jira since you opened it.\nIn Jira now:\n{}\nYours:\n{}\nYours \
         would take its place.",
        whole(theirs),
        whole(ours),
    )
}

impl Asked {
    pub fn about(draft: &PostDraft, question: &str, why: Why) -> Self {
        Self {
            number: Uuid::new_v4(),
            input: draft.input.clone(),
            audience: draft.audience.clone(),
            question: question.into(),
            why,
        }
    }
}
