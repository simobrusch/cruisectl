//! The short text of a story, which is there before the whole one.

use jiff::Timestamp;
use ratatui::style::Style;
use ratatui::text::Span;

use super::Context;
use super::doc::Doc;
use super::shorten::name;
use super::words::age;
use crate::domain::{Readiness, Story, StoryDetails};

/// The times in the text, which is made anew only when one of them changes.
pub fn times(story: Option<&Story>, details: Option<&StoryDetails>, now: Timestamp) -> Vec<String> {
    let whole = details.map(|details| details.comments.iter().map(|comment| comment.at));
    let short = story.filter(|_| details.is_none());
    let short = short.map(|story| story.comments.iter().map(|comment| comment.at));
    let times = whole.into_iter().flatten();
    let times = times.chain(short.into_iter().flatten());
    times.map(|at| age(now, at)).collect()
}

pub const NO_CRITERIA: &str = "None written yet.";

pub fn draw(doc: &mut Doc, story: &Story, context: &Context) {
    draw_readiness(doc, story, context);

    doc.part("description");
    doc.heading("Description", "");
    if story.description.trim().is_empty() {
        doc.note("None written yet.");
    }
    doc.prose(0, &story.description);
    doc.gap();

    let is_empty = story.criteria.is_empty();
    let note = if is_empty { NO_CRITERIA } else { "" };
    draw_criteria(doc, &story.criteria, note);

    doc.part("comments");
    if story.comments.is_empty() {
        doc.note("No comments.");
        return;
    }
    doc.heading("Comments", &story.comments.len().to_string());
    for (number, comment) in story.comments.iter().enumerate() {
        if number > 0 {
            doc.gap();
        }
        let at = age(context.now, comment.at);
        doc.line(vec![
            Span::styled(name(&comment.author.name), doc.theme.title()),
            doc.dim(format!("   {at}")),
        ]);
        doc.prose(2, &comment.text);
    }
}

pub fn draw_readiness(doc: &mut Doc, story: &Story, context: &Context) {
    let (heading, why) = match &story.readiness {
        Readiness::Unclear(why) => ("! Unclear", why),
        Readiness::TooBig(why) => ("! Too big", why),
        Readiness::Unknown | Readiness::Ready => return,
    };
    doc.part("readiness");
    doc.line(vec![Span::styled(heading, context.theme.warning().bold())]);
    doc.prose(0, why);
    doc.gap();
}

/// `note` says what is missing.
pub fn draw_criteria(doc: &mut Doc, criteria: &[String], note: &str) {
    doc.part("criteria");
    doc.heading("Acceptance criteria", "");
    let digits = criteria.len().to_string().len();
    for (number, text) in (1..).zip(criteria) {
        let number = doc.dim(format!("{number:>digits$}  "));
        doc.wrapped(number, text, Style::new());
    }
    if !note.is_empty() {
        let style = doc.theme.dim();
        doc.wrapped(Span::raw(""), note, style);
    }
    doc.gap();
}
