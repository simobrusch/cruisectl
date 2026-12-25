//! Who reviews, and what was said.

use std::collections::BTreeMap;

use ratatui::text::Span;

use super::Context;
use super::diff::{draw_row, number_columns};
use super::doc::{Doc, GAP};
use super::shorten::{Long, fit_path, name};
use super::words::{age, count, verdict_mark};
use crate::domain::{
    Answered, Person, Pr, Remark, RemarkKind, Row, RowKind, Subject, Talk, Thread, ThreadId,
    ThreadKind,
};
use crate::ui::screens::looks::{self, Looks};
use crate::ui::text::{clean, pad, width};

const OPEN: &str = "▾ ";
const FOLDED: &str = "▸ ";
/// Before what was said.
const INDENT: usize = 2;
/// So many lines of code are enough to know the place, if the remark is about fewer.
const FEW_LINES: usize = 8;
const MOST_LINES: usize = 30;
const FENCE: &str = "```";
const NOT_SENT: &str = "You began a review on GitHub and didn't send it. Until you send or delete \
    it there, you can't answer in a conversation.";
const LACKS_LINES: &str = "GitHub didn't send the lines that this is about.";
const NO_TEXT: &str = "Without a text.";
const TOO_MANY: &str = "There are more comments than cruisectl reads.";
const REFUSED: &str = "GitHub didn't give all comments. Look at them in the browser.";
const GOES_ON: &str = "This goes on. Read the rest in the browser.";
const ONLY_HERE: &str = "Only this computer knows.";

/// Which conversations the user folded or unfolded.
pub type Folds = BTreeMap<ThreadId, bool>;

/// Whose page it is, and how they want to see it.
pub struct Reader<'a> {
    pub me: Option<&'a Person>,
    pub folds: Option<&'a Folds>,
}

pub fn draw(doc: &mut Doc, pr: &Pr, looks: &Looks, reader: &Reader, context: &Context) {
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
        draw_talk(doc, talk, reader, context);
    }
}

/// What happens next in a conversation.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Standing {
    /// Somebody still waits.
    Open,
    Answered,
    /// Closed on GitHub.
    Resolved,
}

impl Standing {
    const ALL: [Self; 3] = [Self::Open, Self::Answered, Self::Resolved];

    fn of(thread: &Thread) -> Self {
        if thread.remarks.iter().any(|remark| remark.open) {
            Self::Open
        } else if thread.is_resolved {
            Self::Resolved
        } else {
            Self::Answered
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Open => "Open",
            Self::Answered => "Answered",
            Self::Resolved => "Resolved",
        }
    }
}

/// What nobody waits for shows only one row until the user wants to see more.
pub fn is_folded(thread: &Thread, folds: Option<&Folds>) -> bool {
    let chosen = folds.and_then(|folds| folds.get(&thread.id)).copied();
    chosen.unwrap_or(Standing::of(thread) != Standing::Open)
}

/// The name of the rows above what was said.
pub fn part_of(thread: &Thread) -> String {
    format!("thread {}", thread.id.0)
}

fn part_of_remark(remark: &Remark) -> String {
    format!("remark {}", remark.id.0)
}

/// The conversation with this part of the text, and the remark if the part is only that
/// one's.
pub fn at_part<'a>(talk: &'a Talk, part: &str) -> Option<(&'a Thread, Option<&'a Remark>)> {
    talk.threads.iter().find_map(|thread| {
        if part_of(thread) == part {
            return Some((thread, None));
        }
        let mut remarks = thread.remarks.iter();
        let remark = remarks.find(|remark| part_of_remark(remark) == part)?;
        Some((thread, Some(remark)))
    })
}

fn draw_talk(doc: &mut Doc, talk: &Talk, reader: &Reader, context: &Context) {
    if talk.has_pending_review {
        doc.wrapped(Span::raw(""), NOT_SENT, context.theme.warning());
        doc.gap();
    }
    if talk.is_cut {
        let why = if talk.is_refused { REFUSED } else { TOO_MANY };
        doc.wrapped(Span::raw(""), why, context.theme.warning());
        doc.gap();
    }
    if talk.threads.is_empty() {
        if !talk.is_cut {
            doc.note("No comments.");
        }
        return;
    }
    for standing in Standing::ALL {
        let threads = talk.threads.iter();
        let mut threads: Vec<_> = threads.filter(|x| Standing::of(x) == standing).collect();
        threads.sort_by_key(|thread| thread.remarks.first().map(|remark| remark.at));
        doc.part(standing.name());
        if threads.is_empty() {
            if standing == Standing::Open && !talk.is_cut {
                doc.note("No open comments.");
                doc.gap();
            }
            continue;
        }
        doc.heading(standing.name(), &threads.len().to_string());
        for thread in threads {
            if is_folded(thread, reader.folds) {
                draw_folded(doc, thread, reader, context);
            } else {
                draw_thread(doc, thread, reader, context);
                doc.gap();
            }
        }
        doc.gap();
    }
}

/// In one row: where it is, who began, and how.
fn draw_folded(doc: &mut Doc, thread: &Thread, reader: &Reader, context: &Context) {
    let Some(first) = thread.remarks.first() else {
        return;
    };
    doc.part(part_of(thread));
    let place = fit_path(&place(thread), doc.width * 2 / 5);
    let mut row = vec![
        Span::raw(FOLDED),
        Span::styled(place, context.theme.key()),
        Span::raw(format!("{GAP}{}", who(first, reader.me))),
        doc.dim(format!("{GAP}{}", age(context.now, first.at))),
    ];
    if thread.remarks.len() > 1 {
        let all = count(thread.remarks.len(), "comment", "comments");
        row.push(doc.dim(format!("{GAP}{all}")));
    }
    let mut lines = first.text.lines().map(clean);
    row.push(match lines.find(|line| !line.trim().is_empty()) {
        Some(line) => Span::raw(format!("{GAP}{}", line.trim())),
        None => doc.dim(format!("{GAP}{NO_TEXT}")),
    });
    doc.line(row);
    for remark in &thread.remarks {
        doc.stands_for(part_of_remark(remark));
    }
}

fn draw_thread(doc: &mut Doc, thread: &Thread, reader: &Reader, context: &Context) {
    doc.part(part_of(thread));
    let place = Long::path(Span::styled(place(thread), context.theme.key()));
    let has_lines = thread.kind == ThreadKind::Lines;
    let alone = thread.remarks.first().filter(|_| !has_lines);
    let mut after = Vec::new();
    if let Some(remark) = alone {
        after.push(Span::raw(GAP));
        after.extend(said_by(doc, remark, reader, context));
    }
    if thread.is_outdated {
        let outdated = format!("{GAP}outdated");
        after.push(Span::styled(outdated, context.theme.warning()));
    }
    if thread.is_resolved && Standing::of(thread) == Standing::Open {
        after.push(doc.dim(format!("{GAP}resolved before")));
    }
    doc.line_with(vec![Span::raw(OPEN)], place, after);
    if has_lines {
        draw_code(doc, thread);
    }
    let some_wait = thread.remarks.iter().any(|remark| !remark.open);
    for remark in &thread.remarks {
        doc.part(part_of_remark(remark));
        if has_lines {
            let mut row = vec![Span::raw(" ".repeat(INDENT))];
            row.extend(said_by(doc, remark, reader, context));
            if remark.open && some_wait {
                row.push(Span::styled(format!("{GAP}waits"), context.theme.warning()));
            }
            doc.line(row);
        }
        draw_text(doc, thread, remark);
        if let Some(answer) = remark.answer.as_ref().and_then(answer) {
            doc.wrapped(Span::raw(" ".repeat(INDENT)), &answer, context.theme.good());
        }
    }
}

fn said_by(doc: &Doc, remark: &Remark, reader: &Reader, context: &Context) -> Vec<Span<'static>> {
    let who = who(remark, reader.me);
    vec![
        Span::styled(who, context.theme.title()),
        doc.dim(format!("{GAP}{}", age(context.now, remark.at))),
    ]
}

fn who(remark: &Remark, me: Option<&Person>) -> String {
    let is_me = me.is_some_and(|me| me.id == remark.author.id);
    let mark = match (remark.from_ai, is_me) {
        (true, _) => " (AI)",
        (false, true) => " (you)",
        (false, false) => "",
    };
    name(&remark.author.name) + mark
}

/// The end of the change, as it was then.
fn draw_code(doc: &mut Doc, thread: &Thread) {
    let lines = &thread.lines;
    if lines.is_empty() {
        // Otherwise it is about the whole file.
        if thread.place.as_ref().is_some_and(|x| x.line.is_some()) {
            doc.note(&format!("{}{LACKS_LINES}", " ".repeat(INDENT)));
        }
        return;
    }
    let first = thread.about.map(|(first, _)| first);
    let start = lines
        .iter()
        .position(|row| first.is_some() && row.new == first);
    // If the first one isn't there, all are about lines after it.
    let start = start.or(first.map(|_| 0));
    let wanted = start.map_or(0, |start| lines.len() - start);
    let shown = wanted.clamp(FEW_LINES, MOST_LINES).min(lines.len());
    let shown = &lines[lines.len() - shown..];
    let left_out = first
        .zip(shown.iter().find_map(|row| row.new))
        .map_or(0, |(first, shown)| shown.saturating_sub(first));
    if left_out > 0 {
        let what = match left_out {
            1 => "The first line isn't shown.".into(),
            count => format!("The first {count} lines aren't shown."),
        };
        doc.note(&format!("{}{what}", " ".repeat(INDENT)));
    }
    let columns = number_columns(lines);
    for row in shown {
        draw_row(doc, row, columns);
    }
}

fn draw_text(doc: &mut Doc, thread: &Thread, remark: &Remark) {
    if clean(&remark.text).trim().is_empty() {
        doc.note(&format!("{}{NO_TEXT}", " ".repeat(INDENT)));
        return;
    }
    let pieces = match thread.kind {
        ThreadKind::Lines => pieces(&remark.text),
        _ => vec![Piece::Prose(remark.text.clone())],
    };
    let mut goes_on = remark.is_cut;
    for piece in pieces {
        match piece {
            Piece::Prose(text) => doc.prose(INDENT, &text),
            Piece::Suggestion(lines) => goes_on |= draw_suggestion(doc, thread, &lines),
        }
    }
    if goes_on {
        doc.note(&format!("{}{GOES_ON}", " ".repeat(INDENT)));
    }
}

enum Piece<'a> {
    Prose(String),
    /// The lines that somebody would put there instead.
    Suggestion(Vec<&'a str>),
}

fn pieces(text: &str) -> Vec<Piece<'_>> {
    let mut pieces = Vec::new();
    let mut prose = Vec::new();
    // Another block of code can show how to write a suggestion.
    let mut other_fence = None;
    let mut lines = text.lines();
    while let Some(line) = lines.next() {
        let mark = line.trim_start();
        let ticks = mark.len() - mark.trim_start_matches('`').len();
        let rest = mark[ticks..].trim();
        let is_fence = ticks >= FENCE.len();
        let closes = |open: usize| is_fence && ticks >= open && rest.is_empty();
        if let Some(open) = other_fence {
            other_fence = (!closes(open)).then_some(open);
        } else if is_fence && rest == "suggestion" {
            pieces.push(Piece::Prose(std::mem::take(&mut prose).join("\n")));
            let ends = |line: &&str| {
                let line = line.trim();
                line.len() >= ticks && line.trim_matches('`').is_empty()
            };
            let suggested = lines.by_ref().take_while(|line| !ends(line));
            pieces.push(Piece::Suggestion(suggested.collect()));
            continue;
        } else if is_fence && !rest.contains('`') {
            other_fence = Some(ticks);
        }
        prose.push(line);
    }
    pieces.push(Piece::Prose(prose.join("\n")));
    pieces
}

/// As a change of the lines that the thread is about, if all of them are known.
/// Returns whether a line is too long to show.
fn draw_suggestion(doc: &mut Doc, thread: &Thread, lines: &[&str]) -> bool {
    let old = suggested_against(thread);
    let title = match (&old, lines.is_empty()) {
        (Some(_), true) => "Suggested change: remove these lines".into(),
        (Some(_), false) => "Suggested change".into(),
        (None, is_removed) => {
            let what = if is_removed { "Removes" } else { "Replaces" };
            format!("Suggested change. {what} {}.", numbers(thread.about))
        }
    };
    doc.wrapped(Span::raw(" ".repeat(INDENT)), &title, doc.theme.dim());
    let old = old.unwrap_or_default();
    let removed = old.iter().map(|row| Row {
        kind: RowKind::Removed,
        old: row.new,
        new: None,
        text: row.text.clone(),
    });
    let first = thread.about.map(|(first, _)| first);
    let added = (0..).zip(lines).map(|(at, line): (u32, _)| Row {
        kind: RowKind::Added,
        old: None,
        new: first.map(|first| first.saturating_add(at)),
        text: (*line).into(),
    });
    let is_cut = |row: &Row| row.code().1;
    // The mark of a line that was cut would look like code.
    let whole = |row: Row| Row {
        text: row.code().0.into(),
        ..row
    };
    let added: Vec<Row> = added.collect();
    let has_cut = added.iter().any(is_cut);
    let rows: Vec<Row> = removed.chain(added.into_iter().map(whole)).collect();
    let columns = number_columns(&thread.lines).max(number_columns(&rows));
    for row in &rows {
        draw_row(doc, row, columns);
    }
    has_cut
}

/// The lines that a thread is about, in words.
fn numbers(about: Option<(u32, u32)>) -> String {
    match about {
        Some((first, last)) if first == last => format!("line {first}"),
        Some((first, last)) => format!("lines {first} to {last}"),
        None => "lines that GitHub didn't name".into(),
    }
}

fn suggested_against(thread: &Thread) -> Option<Vec<&Row>> {
    let (first, last) = thread.about?;
    let is_meant = |row: &&Row| row.new.is_some_and(|new| (first..=last).contains(&new));
    let rows: Vec<_> = thread.lines.iter().filter(is_meant).collect();
    let wanted = usize::try_from(last.checked_sub(first)?).ok()? + 1;
    (rows.len() == wanted).then_some(rows)
}

/// What the user or an agent said about it here. That it is resolved, the group says.
fn answer(answer: &Answered) -> Option<String> {
    Some(match answer {
        Answered::Resolved => return None,
        Answered::Seen => format!("Seen. {ONLY_HERE}"),
        Answered::Rejected(why) => format!("Rejected: {} {ONLY_HERE}", ended(&clean(why))),
        Answered::Fixed { commit, in_branch } => {
            let commit: String = clean(&commit.0).chars().take(7).collect();
            match in_branch {
                Some(true) => format!("Fixed in {commit}."),
                Some(false) => format!("Fixed in {commit}, which isn't in the branch."),
                None => format!("Fixed in {commit}. Nobody knows whether the branch has it."),
            }
        }
    })
}

/// So that another sentence can follow.
fn ended(text: &str) -> String {
    let text = text.trim();
    let is_ended = text.ends_with(['.', '!', '?']);
    format!("{text}{}", if is_ended { "" } else { "." })
}

fn place(thread: &Thread) -> String {
    let asks = thread.remarks.first();
    let asks = asks.is_some_and(|remark| remark.kind == RemarkKind::ChangesRequested);
    match (&thread.place, thread.kind) {
        (Some(place), _) => looks::place(place),
        (None, ThreadKind::Review) if asks => "Review that asks for changes".into(),
        (None, ThreadKind::Review) => "Review".into(),
        (None, _) => "General".into(),
    }
}
