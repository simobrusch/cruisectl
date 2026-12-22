//! The text of the story, its criteria and its comments.

use ratatui::style::Style;
use ratatui::text::Span;

use super::Context;
use super::doc::Doc;
use super::shorten::name;
use super::words::age;
use crate::domain::{Readiness, Story};

pub fn draw(doc: &mut Doc, story: &Story, context: &Context) {
    let problem = match &story.readiness {
        Readiness::Unclear(why) => Some(("! Unclear", why)),
        Readiness::TooBig(why) => Some(("! Too big", why)),
        Readiness::Unknown | Readiness::Ready => None,
    };
    if let Some((heading, why)) = problem {
        doc.part("readiness");
        doc.line(vec![Span::styled(heading, context.theme.warning().bold())]);
        doc.prose(0, why);
        doc.gap();
    }

    doc.part("description");
    doc.heading("Description", "");
    if story.description.trim().is_empty() {
        doc.note("None written yet.");
    }
    doc.prose(0, &story.description);
    doc.gap();

    doc.part("criteria");
    doc.heading("Acceptance criteria", "");
    if story.criteria.is_empty() {
        doc.note("None written yet.");
    }
    let digits = story.criteria.len().to_string().len();
    for (number, text) in (1..).zip(&story.criteria) {
        let number = doc.dim(format!("{number:>digits$}  "));
        doc.wrapped(number, text, Style::new());
    }
    doc.gap();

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
            Span::raw(name(&comment.author.name)),
            doc.dim(format!("   {at}")),
        ]);
        doc.prose(2, &comment.text);
    }
}
