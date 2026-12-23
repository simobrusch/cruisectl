//! The text of a card: key, title, pull requests, points, person and status.

use ratatui::text::{Line, Span};

use super::facts::Facts;
use super::status;
use crate::domain::Story;
use crate::ui::screens::words::story_title;
use crate::ui::text::{clean, fit, pad, width, wrap};
use crate::ui::theme::Theme;

/// From this width on, the title is beside the key instead of below it.
const WIDE: usize = 60;
/// Unless a long key leaves less than this for the title.
const LEAST_TITLE_WIDTH: usize = 20;
const MOST_TITLE_LINES: usize = 2;
const PENDING: &str = " …";
const GAP: &str = "  ";

/// The lines of a card, each at most `room` wide.
pub(super) fn lines(
    story: &Story,
    key: &str,
    is_pending: bool,
    facts: &Facts,
    theme: Theme,
    room: usize,
) -> Vec<Line<'static>> {
    let pending = if is_pending { PENDING } else { "" };
    let key = fit(&clean(key), room.saturating_sub(width(pending)));
    let indent = width(&key) + width(pending) + width(GAP);
    let numbers = numbers(story, facts, room.saturating_sub(indent));
    let middle = room.saturating_sub(indent + width(&numbers));

    let beside_width = middle.saturating_sub(width(GAP));
    let is_wide = room >= WIDE && beside_width >= LEAST_TITLE_WIDTH;
    let mut titles = title(
        &story_title(story),
        if is_wide { beside_width } else { room },
    );
    let beside = if is_wide && !titles.is_empty() {
        titles.remove(0)
    } else {
        String::new()
    };
    let top = Line::from(vec![
        Span::styled(key, theme.title()),
        Span::styled(pending, theme.active()),
        Span::raw(GAP),
        Span::raw(pad(&beside, middle)),
        Span::styled(numbers, theme.dim()),
    ]);
    let left = if is_wide { indent } else { 0 };
    let person = story.assignee.as_ref().map(|person| clean(&person.name));
    let below = titles.into_iter().map(|line| " ".repeat(left) + &line);
    [top]
        .into_iter()
        .chain(below.map(Line::raw))
        .chain(status::lines(
            person.as_deref(),
            &facts.about(story, theme),
            theme,
            room,
        ))
        .collect()
}

/// The pull requests and the points. Without room for both, the pull requests
/// go first.
fn numbers(story: &Story, facts: &Facts, room: usize) -> String {
    let points = story.points.map(points);
    let all = [facts.numbers(story), points.clone()];
    let all: Vec<String> = all.into_iter().flatten().collect();
    [all.join(GAP), points.unwrap_or_default()]
        .into_iter()
        .find(|text| width(text) <= room)
        .unwrap_or_default()
}

fn points(points: f32) -> String {
    #[expect(clippy::float_cmp, reason = "only exactly one is singular")]
    let unit = if points == 1.0 { "pt" } else { "pts" };
    format!("{points} {unit}")
}

fn title(title: &str, room: usize) -> Vec<String> {
    let lines = wrap(&clean(title), room);
    if lines.len() <= MOST_TITLE_LINES {
        return lines;
    }
    let (whole, rest) = lines.split_at(MOST_TITLE_LINES - 1);
    [whole, &[fit(&rest.join(" "), room)]].concat()
}
