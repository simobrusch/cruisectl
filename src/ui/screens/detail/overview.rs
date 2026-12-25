//! What the state is, and what is next.

use ratatui::style::Style;
use ratatui::text::Span;

use super::Context;
use super::agent;
use super::doc::{Doc, GAP, LABEL};
use super::shorten::{Long, name};
use super::subject::{NoChecks, Subject};
use super::waiting::waits;
use super::words::{age, link_text, open_threads, pr_state, run_mark, verdict_mark};
use crate::domain::{Link, Pr, Readiness, Run, RunState, Story};
use crate::ui::text::{clean, pad, width};
use crate::ui::theme::Theme;

pub fn draw(doc: &mut Doc, subject: &Subject, context: &Context) {
    draw_waits(doc, subject, context);
    doc.gap();
    doc.part("state");
    if let Some(story) = subject.story {
        draw_story(doc, subject, story);
    }
    if subject.story.is_some() || !subject.sessions.is_empty() {
        match subject.newest_session() {
            Some(session) => {
                let (agent, state) = agent::state(session, context);
                doc.field_with("Agent", agent, state);
            }
            None => doc.field("Agent", vec![Span::raw("None")]),
        }
    }
    if subject.prs.is_empty() {
        doc.field("Pull request", vec![Span::raw("None yet")]);
    }
    for pr in &subject.prs {
        doc.gap();
        doc.part(format!("pr {}", pr.id));
        draw_pr(doc, subject, pr);
    }
}

fn draw_waits(doc: &mut Doc, subject: &Subject, context: &Context) {
    doc.part("waiting");
    doc.heading("Waiting for", "");
    let waits = waits(subject);
    if waits.is_empty() {
        let text = if subject.is_done() {
            "Nobody. This story is done."
        } else {
            "Nobody."
        };
        doc.line(vec![Span::raw(text)]);
        return;
    }
    let ages = waits.iter().map(|wait| {
        let since = wait.since.map(|since| age(context.now, since));
        since.unwrap_or_default()
    });
    let ages: Vec<String> = ages.collect();
    let widest = |widths: &mut dyn Iterator<Item = usize>| widths.max().unwrap_or(0);
    let names = widest(&mut waits.iter().map(|wait| width(&wait.who) + 2)).max(LABEL);
    let texts = widest(&mut waits.iter().map(|wait| width(&wait.what)));
    let fixed = names + GAP.len() + widest(&mut ages.iter().map(|age| width(age)));
    let texts = texts.min(doc.width.saturating_sub(fixed));
    for (wait, since) in waits.iter().zip(ages) {
        let style = if wait.is_mine() {
            context.theme.warning().bold()
        } else {
            Style::new()
        };
        doc.line(vec![
            Span::styled(pad(&wait.who, names), style),
            Span::raw(pad(&wait.what, texts)),
            doc.dim(format!("{GAP}{since}")),
        ]);
    }
}

fn draw_story(doc: &mut Doc, subject: &Subject, story: &Story) {
    let sprint = subject.snapshot.sprints.iter();
    let sprint = sprint
        .clone()
        .find(|sprint| Some(sprint.id) == story.sprint);
    let sprint = match (sprint, story.sprint) {
        (Some(sprint), _) => clean(&sprint.name),
        (None, Some(_)) => "Another sprint".into(),
        (None, None) => "None, in the backlog".into(),
    };
    let person = match &story.assignee {
        Some(person) if subject.is_me(person) => format!("{} (you)", clean(&person.name)),
        Some(person) => clean(&person.name),
        None => "Nobody yet".into(),
    };
    let points = story.points.map(|points| points.to_string());
    let points = points.unwrap_or_else(|| "Not estimated".into());
    let board = subject.snapshot.board;
    let rows = [
        ("Status", clean(&story.status.name)),
        ("Person", person),
        ("Points", points),
    ];
    let place = if board.has_sprints() {
        Some(("Sprint", sprint))
    } else if !board.has_backlog() {
        None
    } else if subject.snapshot.is_in_backlog(story) {
        Some(("Place", "In the backlog".into()))
    } else {
        Some(("Place", "On the board".into()))
    };
    for (label, value) in rows.into_iter().chain(place) {
        doc.field(label, vec![Span::raw(value)]);
    }
    let (text, style) = readiness(&story.readiness, doc.theme);
    doc.long_field("Readiness", &text, style);
}

fn readiness(readiness: &Readiness, theme: Theme) -> (String, Style) {
    match readiness {
        Readiness::Unknown => ("Not checked yet".into(), Style::new()),
        Readiness::Ready => ("✓ Ready".into(), theme.good()),
        Readiness::Unclear(why) => (format!("! Unclear: {why}"), theme.warning()),
        Readiness::TooBig(why) => (format!("! Too big: {why}"), theme.warning()),
    }
}

fn draw_pr(doc: &mut Doc, subject: &Subject, pr: &Pr) {
    let title = format!("#{} {}", pr.id.number, clean(&pr.title));
    let state = doc.dim(format!("{GAP}{}", pr_state(pr)));
    doc.field_with("Pull request", Long::text(Span::raw(title)), vec![state]);
    // What the branch or the title says needs no word.
    if !matches!(pr.link, Link::Branch | Link::Title) {
        doc.field("Story", vec![Span::raw(link_text(pr))]);
    }
    if !pr.also.is_empty() {
        let also: Vec<String> = pr.also.iter().map(|key| clean(&key.0)).collect();
        doc.long_field("Also names", &also.join(", "), Style::new());
    }
    if !subject.is_me(&pr.author) {
        doc.field("Author", vec![Span::raw(clean(&pr.author.name))]);
    }
    let (current, _) = subject.runs_of(pr);
    let others = subject.other_checks(pr);
    let others = others.iter().map(|(state, _)| *state);
    let nothing = match subject.no_checks(pr) {
        NoChecks::Unread => "Not read yet",
        NoChecks::NoneRan => "None ran yet",
        NoChecks::NoneFound => "None among the newest runs",
    };
    doc.field("Checks", checks(&current, others, nothing, doc.theme));
    doc.field_list("Reviews", reviews(pr, doc.theme));
    doc.field("Comments", vec![Span::raw(comments(pr))]);
}

/// How many jobs are in which state, the most urgent first, or `nothing` without any.
fn checks(
    runs: &[&Run],
    others: impl Iterator<Item = RunState>,
    nothing: &'static str,
    theme: Theme,
) -> Vec<Span<'static>> {
    // A run that has not started its jobs counts as one.
    let states: Vec<RunState> = runs
        .iter()
        .flat_map(|run| {
            let jobs: Vec<_> = run.known_jobs().iter().map(|job| job.state).collect();
            if jobs.is_empty() {
                vec![run.state]
            } else {
                jobs
            }
        })
        .chain(others)
        .collect();
    let mut counts = Vec::new();
    let mut worst = None;
    for state in [
        RunState::Failed,
        RunState::TimedOut,
        RunState::StartupFailure,
        RunState::WaitingForApproval,
        RunState::ActionRequired,
        RunState::Other,
        RunState::Running,
        RunState::Queued,
        RunState::Cancelled,
        RunState::Stale,
        RunState::Passed,
        RunState::Neutral,
        RunState::Skipped,
    ] {
        let number = states.iter().filter(|other| **other == state).count();
        if number > 0 {
            let mark = run_mark(state, theme);
            counts.push(format!("{number} {}", mark.word));
            worst.get_or_insert(mark);
        }
    }
    match worst {
        Some(mark) => {
            let text = format!("{} {}", mark.symbol, counts.join(", "));
            vec![Span::styled(text, mark.style)]
        }
        None => vec![Span::raw(nothing)],
    }
}

fn reviews(pr: &Pr, theme: Theme) -> Vec<Span<'static>> {
    if pr.reviewers.is_empty() {
        return vec![Span::raw("Nobody was asked yet")];
    }
    let review = |review: &crate::domain::Review| {
        let mark = verdict_mark(review.verdict, theme);
        let text = format!("{} {} {}", mark.symbol, name(&review.name()), mark.word);
        Span::styled(text, mark.style)
    };
    pr.reviewers.iter().map(review).collect()
}

fn comments(pr: &Pr) -> String {
    let Some(remarks) = &pr.remarks else {
        return match pr.open_threads {
            None => "Not read yet".into(),
            Some(0) => "No open threads, the rest is not read yet".into(),
            Some(number) => format!("{}, not read yet", open_threads(number)),
        };
    };
    let open = remarks.iter().filter(|c| c.open).count();
    match (open, remarks.len() - open) {
        (0, 0) => "None".into(),
        (0, resolved) => format!("{resolved} resolved"),
        (open, 0) => format!("{open} open"),
        (open, resolved) => format!("{open} open, {resolved} resolved"),
    }
}
