//! What an agent did, as recorded.

use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::Context;
use super::doc::{Doc, GAP};
use super::shorten::{Long, fit_with, name};
use super::subject::Subject;
use super::words::{age, session_mark};
use crate::domain::{How, Session, SessionState, Wants};
use crate::ui::text::clean;

const NOTE: &str = "Recorded output. Live terminals are in :agents.";

/// Every session, the newest last. Its state is shown above the text.
pub fn draw(doc: &mut Doc, subject: &Subject, context: &Context) {
    let Some((newest, earlier)) = subject.sessions.split_last() else {
        doc.note(if subject.knows_works() {
            "No agent has worked on this story yet."
        } else {
            "It isn't known yet whether agents work on this story by themselves."
        });
        return;
    };
    doc.follows = true;
    for session in earlier {
        draw_whole(doc, session, context);
        doc.gap();
    }
    if earlier.is_empty() {
        draw_output(doc, newest);
    } else {
        draw_whole(doc, newest, context);
    }
}

/// The sessions below the works, which come first because they have the questions.
pub fn draw_below(doc: &mut Doc, sessions: &[&Session], context: &Context) {
    if sessions.is_empty() {
        return;
    }
    doc.part("sessions");
    doc.heading("In terminals", "");
    doc.note(NOTE);
    for session in sessions {
        doc.gap();
        draw_whole(doc, session, context);
    }
}

fn draw_whole(doc: &mut Doc, session: &Session, context: &Context) {
    let (agent, rest) = head(session, context);
    doc.part(format!("session {}", session.id));
    doc.line_with(Vec::new(), agent, rest);
    draw_output(doc, session);
}

/// The state of the newest session and what its output is.
pub fn pinned(newest: &Session, context: &Context) -> Vec<Line<'static>> {
    let note = Span::styled(NOTE, context.theme.dim());
    vec![
        head_line(newest, context),
        Line::from(note),
        Line::default(),
    ]
}

/// The agent with its state, age and repo.
pub fn head_line(session: &Session, context: &Context) -> Line<'static> {
    let (agent, rest) = head(session, context);
    fit_with(Vec::new(), agent, rest, context.width).0
}

fn head(session: &Session, context: &Context) -> (Long, Vec<Span<'static>>) {
    let repo = format!("{GAP}{}", clean(&session.repo));
    let (agent, mut rest) = state(session, context);
    rest.push(Span::styled(repo, context.theme.dim()));
    (agent, rest)
}

/// The agent, and behind it its state and age.
pub fn state(session: &Session, context: &Context) -> (Long, Vec<Span<'static>>) {
    let since = age(context.now, session.since);
    let rest = vec![
        Span::raw(GAP),
        session_mark(&session.state, context.theme).span(),
        Span::styled(format!("{GAP}{since}"), context.theme.dim()),
    ];
    (Long::text(Span::raw(clean(&session.agent))), rest)
}

/// The output, and at its end the question or the reason for stopping.
pub fn draw_output(doc: &mut Doc, session: &Session) {
    if session.output.trim().is_empty() {
        doc.note("No output yet.");
    }
    doc.recorded(0, &session.output, Style::new());
    let agent = name(&session.agent);
    let end = match &session.state {
        SessionState::Waiting(why) => {
            Some((question(&agent, why.wants), &*why.text, doc.theme.warning()))
        }
        SessionState::Failed(text) => {
            Some((format!("✗ {agent} failed"), &**text, doc.theme.danger()))
        }
        SessionState::Ended(how) => {
            Some((format!("- {agent} ended"), ended(*how), doc.theme.dim()))
        }
        _ => None,
    };
    if let Some((heading, text, style)) = end {
        doc.gap();
        doc.line(vec![Span::styled(heading, style.bold())]);
        doc.prose(0, text);
    }
    for note in &session.notes {
        doc.gap();
        doc.prose(0, note);
    }
}

fn question(agent: &str, wants: Wants) -> String {
    match wants {
        Wants::Unknown | Wants::Answer => format!("? {agent} asks"),
        Wants::Permission => format!("? {agent} needs permission"),
        Wants::Login => format!("? {agent} needs a login"),
        Wants::Turn => format!("? {agent} is done with its turn"),
    }
}

fn ended(how: How) -> &'static str {
    match how {
        How::Stopped => "You stopped it.",
        How::EngineStopped => "It was stopped with the engine.",
        How::EngineLost => "The engine ended unexpectedly, and the agent with it.",
    }
}
