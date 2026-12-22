//! Who reviews, and what was said.

use ratatui::text::Span;

use super::Context;
use super::doc::{Doc, GAP};
use super::shorten::{Long, name};
use super::words::{age, verdict_mark};
use crate::domain::{Comment, Pr};
use crate::ui::text::{clean, pad, width};

pub fn draw(doc: &mut Doc, pr: &Pr, context: &Context) {
    doc.part("reviewers");
    doc.heading("Reviewers", "");
    if pr.reviewers.is_empty() {
        doc.note("Nobody was asked yet.");
    }
    let names = pr.reviewers.iter().map(|r| width(&name(&r.person.name)));
    let names = names.max().unwrap_or(0);
    for review in &pr.reviewers {
        let mark = verdict_mark(review.verdict, context.theme);
        let person = pad(&name(&review.person.name), names);
        doc.line(vec![
            Span::styled(format!("{} ", mark.symbol), mark.style),
            Span::raw(format!("{person}{GAP}")),
            Span::styled(mark.word, mark.style),
            doc.dim(format!("   {}", age(context.now, review.asked))),
        ]);
    }
    doc.gap();
    if pr.comments.is_empty() {
        doc.note("No comments.");
        return;
    }
    let (resolved, open): (Vec<_>, Vec<_>) = pr.comments.iter().partition(|c| c.resolved);
    draw_group(doc, "Open", open, context);
    doc.gap();
    draw_group(doc, "Resolved", resolved, context);
}

/// Comments, the oldest first.
fn draw_group(doc: &mut Doc, group: &str, mut comments: Vec<&Comment>, context: &Context) {
    doc.part(group);
    if comments.is_empty() {
        doc.note(&format!("No {} comments.", group.to_lowercase()));
        return;
    }
    doc.heading(group, &comments.len().to_string());
    comments.sort_by_key(|comment| comment.at);
    for (index, comment) in comments.into_iter().enumerate() {
        if index > 0 {
            doc.gap();
        }
        let place = comment.place.as_deref().map_or("General".into(), clean);
        let ai = if comment.from_ai { " (AI)" } else { "" };
        let at = age(context.now, comment.at);
        doc.part(format!(
            "{group} {} {place} {}",
            comment.at, comment.author.id
        ));
        let author = format!("{GAP}{}{ai}", name(&comment.author.name));
        let after = vec![Span::raw(author), doc.dim(format!("{GAP}{at}"))];
        let place = Long::path(Span::styled(place, context.theme.key()));
        doc.line_with(Vec::new(), place, after);
        doc.prose(2, &comment.text);
    }
}
