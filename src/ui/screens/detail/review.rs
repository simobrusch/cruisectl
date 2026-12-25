//! Who reviews, and what was said.

use ratatui::text::Span;

use super::Context;
use super::doc::{Doc, GAP};
use super::shorten::{Long, name};
use super::words::{age, verdict_mark};
use crate::domain::{Pr, Remark, Subject, Talk, Thread};
use crate::ui::screens::looks::Looks;
use crate::ui::text::{clean, pad, width};

pub fn draw(doc: &mut Doc, pr: &Pr, looks: &Looks, context: &Context) {
    doc.part("reviewers");
    doc.heading("Reviewers", "");
    if pr.reviewers.is_empty() {
        doc.note("Nobody was asked yet.");
    }
    let names = pr.reviewers.iter().map(|r| width(&name(&r.name())));
    let names = names.max().unwrap_or(0);
    for review in &pr.reviewers {
        let mark = verdict_mark(review.verdict, context.theme);
        let asked = review.asked.map(|asked| age(context.now, asked));
        let person = pad(&name(&review.name()), names);
        doc.line(vec![
            Span::styled(format!("{} ", mark.symbol), mark.style),
            Span::raw(format!("{person}{GAP}")),
            Span::styled(mark.word, mark.style),
            doc.dim(format!("   {}", asked.unwrap_or_default())),
        ]);
    }
    doc.gap();
    let at = Subject::Talk(pr.id.clone());
    if let Some((state, style)) = looks.state(&at, context.now, context.theme) {
        doc.wrapped(Span::raw(""), &state, style);
        doc.gap();
    }
    if let Some(talk) = looks.talk(&pr.id) {
        draw_talk(doc, talk, context);
    }
}

fn draw_talk(doc: &mut Doc, talk: &Talk, context: &Context) {
    if talk.is_cut {
        doc.note("There are more comments than cruisectl reads.");
        doc.gap();
    }
    let remarks = talk.threads.iter().flat_map(|thread| {
        let remarks = thread.remarks.iter();
        remarks.map(move |remark| (thread, remark))
    });
    let remarks: Vec<_> = remarks.collect();
    if remarks.is_empty() {
        doc.note("No comments.");
        return;
    }
    let is_resolved =
        |(thread, remark): &(&Thread, &Remark)| thread.is_resolved || remark.is_settled();
    let (resolved, open) = remarks.into_iter().partition(is_resolved);
    draw_group(doc, "Open", open, context);
    doc.gap();
    draw_group(doc, "Resolved", resolved, context);
}

/// Comments, the oldest first.
fn draw_group(doc: &mut Doc, group: &str, mut remarks: Vec<(&Thread, &Remark)>, context: &Context) {
    doc.part(group);
    if remarks.is_empty() {
        doc.note(&format!("No {} comments.", group.to_lowercase()));
        return;
    }
    doc.heading(group, &remarks.len().to_string());
    remarks.sort_by_key(|(_, remark)| remark.at);
    for (index, (thread, remark)) in remarks.into_iter().enumerate() {
        if index > 0 {
            doc.gap();
        }
        doc.part(format!("{group} {}", remark.id.0));
        let ai = if remark.from_ai { " (AI)" } else { "" };
        let at = age(context.now, remark.at);
        let author = format!("{GAP}{}{ai}", name(&remark.author.name));
        let after = vec![Span::raw(author), doc.dim(format!("{GAP}{at}"))];
        let place = Long::path(Span::styled(place(thread), context.theme.key()));
        doc.line_with(Vec::new(), place, after);
        if clean(&remark.text).trim().is_empty() {
            doc.note("  Without a text.");
        } else {
            doc.prose(2, &remark.text);
        }
    }
}

fn place(thread: &Thread) -> String {
    let Some(place) = &thread.place else {
        return "General".into();
    };
    let line = place.line.map(|line| format!(":{line}"));
    clean(&place.path) + &line.unwrap_or_default()
}
