//! Whether a story can be started, who says so, and what is still open.

use ratatui::style::Style;
use ratatui::text::Span;

use super::doc::Doc;
use crate::domain::{Holds, Readiness, ReadyBy, Story, StoryMark};
use crate::ui::text::clean;
use crate::ui::theme::Theme;

/// What to do about an answer that may be old.
pub const AGAIN: &str = "Check it again with :ready.";

/// The row in the overview.
pub fn row(story: &Story, theme: Theme) -> (String, Style) {
    let says = |mark: &StoryMark| format!(" ({})", who(&mark.by));
    let by = story.mark.as_deref().map(says).unwrap_or_default();
    match (&story.readiness, story.mark.as_deref()) {
        (Readiness::Ready, _) => (format!("✓ Ready{by}"), theme.good()),
        (Readiness::Unclear(why), _) => (format!("! Unclear{by}: {why}"), theme.warning()),
        (Readiness::TooBig(why), _) => (format!("! Too big{by}: {why}"), theme.warning()),
        (Readiness::Unknown, Some(mark)) => {
            let text = format!("? {} {AGAIN}", doubt(mark.holds));
            (text, theme.warning())
        }
        (Readiness::Unknown, None) => ("Not checked yet".into(), Style::new()),
    }
}

fn who(by: &ReadyBy) -> String {
    match by {
        ReadyBy::Rules => "by the rules of cruisectl".into(),
        ReadyBy::Agent(name) => format!("says {}", clean(name)),
        ReadyBy::Me => "you said so".into(),
    }
}

fn doubt(holds: Holds) -> &'static str {
    match holds {
        Holds::Yes | Holds::Changed => "Changed since the last check.",
        Holds::Unsure => "It isn't clear whether the last check still holds.",
    }
}

/// The start of the tab Story, if there is something to clear up.
pub fn draw(doc: &mut Doc, story: &Story, theme: Theme) {
    let mark = story.mark.as_deref();
    let old = mark.filter(|_| story.readiness == Readiness::Unknown);
    let style = theme.warning().bold();
    doc.part("readiness");
    if let Some(old) = old {
        doc.wrapped(
            Span::raw(""),
            &format!("? {} {AGAIN}", doubt(old.holds)),
            style,
        );
        doc.gap();
    }
    let answer = old.map_or(&story.readiness, |old| &old.answer.readiness);
    let (heading, why) = match answer {
        Readiness::Unclear(why) => ("Unclear", why),
        Readiness::TooBig(why) => ("Too big", why),
        Readiness::Unknown | Readiness::Ready => return,
    };
    let by = mark.map(|mark| doc.dim(format!("  {}", who(&mark.by))));
    let heading = match old {
        Some(_) => doc.dim(format!("Before: {}", heading.to_lowercase())),
        None => Span::styled(format!("! {heading}"), style),
    };
    doc.line([heading].into_iter().chain(by).collect());
    doc.prose(0, why);
    let questions = mark.map_or(&[][..], |mark| &mark.answer.questions);
    if !questions.is_empty() {
        doc.gap();
        doc.heading("Open questions", "");
    }
    for (number, question) in (1..).zip(questions) {
        let number = doc.dim(format!("{number}  "));
        doc.wrapped(number, question, Style::new());
    }
    doc.gap();
}
