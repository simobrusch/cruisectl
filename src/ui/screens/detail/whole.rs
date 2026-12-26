//! The whole story: its formatted text, what belongs to it and what was said.

use ratatui::style::Style;
use ratatui::text::Span;

use super::doc::{Doc, GAP, Link};
use super::shorten::{Long, name};
use super::talk::part_of;
use super::words::age;
use super::{Context, readiness, rich, story};
use crate::domain::{Attachment, Linked, RichComment, Story, StoryDetails, read_criteria};
use crate::ui::text::{clean, fit, pad, width};

/// The widest relation, such as `is blocked by`.
const MAX_RELATION: usize = 20;
const NONE_READ: &str = "None could be read.";

pub fn draw(doc: &mut Doc, short: &Story, details: &StoryDetails, context: &Context) {
    readiness::draw(doc, short, context.theme);

    doc.part("description");
    doc.heading("Description", "");
    if details.description.is_empty() {
        doc.note("None written yet.");
    }
    rich::draw(doc, 0, &details.description);
    doc.gap();

    draw_criteria(doc, details);
    draw_stories(doc, "Subtasks", &details.subtasks);
    draw_stories(doc, "Links", &details.links);
    draw_attachments(doc, &details.attachments);
    draw_comments(doc, details, context);
}

/// Those in the description aren't shown a second time, but what was not read as
/// one is named.
fn draw_criteria(doc: &mut Doc, details: &StoryDetails) {
    let found = read_criteria(&details.description);
    let names = found.unread.iter().chain(&found.remarks);
    let names: Vec<_> = names.map(|name| format!("“{name}”")).collect();
    let mut note = String::new();
    if !names.is_empty() {
        note = clean(&format!("Not read as a criterion: {}.", names.join(", ")));
    }
    if details.criteria.is_empty() {
        let none = if names.is_empty() {
            story::NO_CRITERIA.into()
        } else {
            format!("{NONE_READ} {note}")
        };
        return story::draw_criteria(doc, &[], &none);
    }
    let is_shown = details.has_criteria_in_description();
    let criteria = if is_shown { &[] } else { &details.criteria[..] };
    if !(criteria.is_empty() && note.is_empty()) {
        story::draw_criteria(doc, criteria, &note);
    }
}

fn draw_stories(doc: &mut Doc, title: &str, stories: &[Linked]) {
    if stories.is_empty() {
        return;
    }
    doc.part(title);
    doc.heading(title, &stories.len().to_string());
    let relation = |story: &Linked| fit(&clean(&story.relation), MAX_RELATION);
    let column = |text: &dyn Fn(&Linked) -> String| {
        let widths = stories.iter().map(|story| width(&text(story)));
        widths.max().unwrap_or(0)
    };
    let relations = column(&relation);
    let keys = column(&|story| name(&story.key.0));
    for story in stories {
        let mut before = Vec::new();
        if relations > 0 {
            before.push(doc.dim(pad(&relation(story), relations) + GAP));
        }
        let key = pad(&name(&story.key.0), keys);
        before.push(Span::styled(key + "  ", doc.theme.key()));
        let title = Long::text(Span::raw(clean(&story.title)));
        let status = format!("{GAP}{}", name(&story.status));
        let status = Span::styled(status, Style::new());
        doc.line_with(before, title, vec![status]);
        let columns = doc.rows.last().map_or(0, |row| row.line.width());
        doc.link(vec![(0..columns, Link::Story(story.key.clone()))]);
    }
    doc.gap();
}

fn draw_attachments(doc: &mut Doc, attachments: &[Attachment]) {
    if attachments.is_empty() {
        return;
    }
    doc.part("attachments");
    doc.heading("Attachments", &attachments.len().to_string());
    for attachment in attachments {
        let name = Long::text(Span::raw(clean(&attachment.name)));
        let size = doc.dim(format!("{GAP}{}", size(attachment.size)));
        doc.line_with(Vec::new(), name, vec![size]);
    }
    doc.gap();
}

/// Oldest first, as in a talk.
fn draw_comments(doc: &mut Doc, details: &StoryDetails, context: &Context) {
    let (comments, older) = (&details.comments, details.older_comments);
    doc.part("comments");
    let count = comments.len();
    if let Some(why) = &details.comments_problem {
        let what = match count {
            0 => "The comments are missing.",
            _ => "Some comments may be missing.",
        };
        let style = doc.theme.warning();
        doc.wrapped(
            Span::styled("! ", style),
            &format!("{what} {}", clean(why)),
            style,
        );
        doc.gap();
    } else if count == 0 && older == 0 {
        doc.note("No comments.");
    }
    if count == 0 && older == 0 {
        return;
    }
    if older == 0 {
        doc.heading("Comments", &count.to_string());
    } else {
        let all = u64::try_from(count)
            .unwrap_or(u64::MAX)
            .saturating_add(older);
        doc.heading("Comments", &format!("the newest {count} of {all}"));
        doc.note(&match older {
            1 => "The oldest one is only in the browser.".into(),
            _ => format!("The {older} older ones are only in the browser."),
        });
        doc.gap();
    }
    for (number, comment) in comments.iter().enumerate() {
        if number > 0 {
            doc.gap();
        }
        doc.part(part_of(comment));
        let at = age(context.now, comment.at);
        doc.line(vec![
            Span::styled(name(&comment.author.name), doc.theme.title()),
            doc.dim(format!("   {at}")),
            Span::styled(limits(comment), doc.theme.warning()),
        ]);
        rich::draw(doc, 2, &comment.text);
    }
}

/// Who sees it, if not everybody.
fn limits(comment: &RichComment) -> String {
    let audience = comment.audience.as_ref();
    audience.map_or(String::new(), |audience| clean(&format!("   {audience}")))
}

/// Such as `512 B`, `145 KB` or `2.2 MB`.
fn size(bytes: u64) -> String {
    const UNIT: u64 = 1024;
    let names = ["KB", "MB", "GB"];
    if bytes < UNIT {
        return format!("{bytes} B");
    }
    let mut unit = UNIT;
    let mut name = names[0];
    for next in &names[1..] {
        if bytes / unit < UNIT {
            break;
        }
        unit *= UNIT;
        name = next;
    }
    let whole = bytes / unit;
    let tenth = bytes % unit * 10 / unit;
    if whole < 10 {
        format!("{whole}.{tenth} {name}")
    } else {
        format!("{whole} {name}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_use_the_largest_unit() {
        for (bytes, text) in [
            (0, "0 B"),
            (1023, "1023 B"),
            (1024, "1.0 KB"),
            (148_213, "144 KB"),
            (2_411_724, "2.2 MB"),
            (5_000_000_000, "4.6 GB"),
            (u64::MAX, "17179869183 GB"),
        ] {
            assert_eq!(size(bytes), text);
        }
    }
}
