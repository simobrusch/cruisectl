//! Which rows belong to one scenario.

use std::ops::Range;

use super::content::counts;
use super::rows::{Row, RowKind};
use super::steps::{Step, Word, has_two_parts, is_alone, is_whole};

/// More between two steps are criteria of their own.
const MOST_BETWEEN: usize = 2;

/// Rows from the first one to before the last one.
pub(super) struct Run {
    pub title: Option<usize>,
    pub steps: Range<usize>,
    pub end: usize,
    pub has_result: bool,
    /// The rows between the steps that are none, in order.
    pub between: Vec<usize>,
}

/// Whether a scenario or a background starts here. It looks only at the next
/// steps, so that it is fast for each row.
pub(super) fn opens(rows: &[Row], at: usize) -> bool {
    let Some(row) = rows.get(at) else {
        return false;
    };
    match row.kind {
        RowKind::Title(Word::Scenario | Word::Background) => first_step(rows, at).is_some(),
        RowKind::Step(_) if is_whole(&row.text) => false,
        RowKind::Step(Step::Given) => !is_sentence(rows, at),
        RowKind::Step(Step::When) => has_then(rows, at),
        _ => false,
    }
}

/// Whether a "Given" only starts like a step and says itself what happens then.
fn is_sentence(rows: &[Row], at: usize) -> bool {
    if !has_two_parts(&rows[at].text) {
        return false;
    }
    let mut step = at;
    for next in at + 1..rows.len() {
        match rows[next].kind {
            _ if rows[next].frame != rows[at].frame => return true,
            RowKind::Step(Step::And) => step = next,
            RowKind::Step(Step::Then) => return false,
            RowKind::Step(Step::When) => return !is_step(rows, next),
            _ if belongs(rows, step, next) => {}
            _ => return true,
        }
    }
    true
}

/// Whether a "When" after a "Given" is more than a sentence of its own.
fn is_step(rows: &[Row], when: usize) -> bool {
    let text = &rows[when].text;
    is_whole(text) || !has_two_parts(text) || has_then(rows, when)
}

/// With a "Then" it is a scenario of its own, whatever its title says.
pub(super) fn background(rows: &[Row], at: usize) -> Option<Run> {
    let is_one = rows[at].kind == RowKind::Title(Word::Background);
    let run = scenario(rows, at).filter(|_| is_one)?;
    (!run.has_result).then_some(run)
}

pub(super) fn scenario(rows: &[Row], at: usize) -> Option<Run> {
    if !opens(rows, at) {
        return None;
    }
    if !matches!(rows[at].kind, RowKind::Title(_)) {
        return Some(steps(rows, at));
    }
    let first = first_step(rows, at)?;
    let run = steps(rows, first);
    let is_given = rows[first].kind == RowKind::Step(Step::Given);
    let is_background = rows[at].kind == RowKind::Title(Word::Background);
    let is_told = !is_background && is_given && is_sentence(rows, first);
    Some(Run {
        title: Some(at),
        has_result: run.has_result || is_told,
        ..run
    })
}

/// The step right below a title. The same paragraph can say more before it.
fn first_step(rows: &[Row], title: usize) -> Option<usize> {
    let is_more = |row: &&Row| row.at == rows[title].at && row.kind == RowKind::Text;
    let first = title + 1 + rows[title + 1..].iter().take_while(is_more).count();
    let row = rows
        .get(first)
        .filter(|row| row.frame == rows[title].frame)?;
    let RowKind::Step(step) = row.kind else {
        return None;
    };
    let is_background = rows[title].kind == RowKind::Title(Word::Background);
    let starts = match step {
        Step::Given | Step::Then => true,
        Step::When => is_background || is_whole(&row.text) || has_then(rows, first),
        Step::And => is_background,
    };
    starts.then_some(first)
}

/// Whether a "Then" follows this "When".
fn has_then(rows: &[Row], when: usize) -> bool {
    let mut step = when;
    let mut at = when + 1;
    while let Some(row) = rows.get(at) {
        match row.kind {
            RowKind::Step(Step::And) if row.frame == rows[when].frame => step = at,
            RowKind::Step(Step::Then) => return row.frame == rows[when].frame,
            _ if belongs(rows, step, at) => {}
            _ => match behind_remark(rows, at, false) {
                Some(next) => {
                    at = next;
                    continue;
                }
                None => return false,
            },
        }
        at += 1;
    }
    false
}

/// The step behind a sentence or a picture that starts here. After a result only
/// pictures can stand between, because a sentence is a criterion there.
fn behind_remark(rows: &[Row], at: usize, has_result: bool) -> Option<usize> {
    let is_remark = |row: &&Row| {
        let is_text = row.kind == RowKind::Text && row.depth.is_none();
        is_text && row.frame == rows[at].frame && !(has_result && counts(row.text.trim()))
    };
    let remarks = rows[at..].iter().take_while(is_remark);
    let mut count = 0;
    let mut starts = 0;
    for row in remarks {
        count += 1;
        starts += usize::from(!row.goes_on);
        if starts > MOST_BETWEEN {
            return None;
        }
    }
    let next = rows.get(at + count)?;
    let is_step = matches!(next.kind, RowKind::Step(_)) && next.frame == rows[at].frame;
    (count > 0 && !rows[at].goes_on && !next.goes_on && is_step).then_some(at + count)
}

/// The same if that step goes on with the scenario before.
fn goes_on_behind(rows: &[Row], at: usize, has_result: bool) -> Option<usize> {
    behind_remark(rows, at, has_result).filter(|next| match rows[*next].kind {
        RowKind::Step(Step::Then | Step::And) => true,
        RowKind::Step(Step::When) => !has_result && is_step(rows, *next),
        _ => false,
    })
}

/// The steps from this one on.
fn steps(rows: &[Row], first: usize) -> Run {
    let mut step = first;
    let mut phase = Step::And;
    let mut end = first;
    let mut between = Vec::new();
    while let Some(row) = rows.get(end) {
        if row.frame != rows[first].frame {
            break;
        }
        if let RowKind::Step(kind) = row.kind {
            let is_next = match kind {
                Step::Given => phase > Step::Given,
                Step::When => phase == Step::Then,
                Step::Then | Step::And => false,
            };
            if is_next && !is_rest(rows, end) {
                break;
            }
            phase = if is_whole(&row.text) {
                Step::Then
            } else {
                phase.max(kind)
            };
            step = end;
        } else if !belongs(rows, step, end) && !is_rest(rows, end) {
            let Some(next) = goes_on_behind(rows, end, phase == Step::Then) else {
                break;
            };
            between.extend(end..next);
            end = next;
            continue;
        }
        end += 1;
    }
    let steps = first..end;
    Run {
        title: None,
        steps,
        end: after_examples(rows, end),
        has_result: phase == Step::Then,
        between,
    }
}

/// Whether the row is in the same line as the one before and starts nothing, so
/// that it would get lost alone.
fn is_rest(rows: &[Row], at: usize) -> bool {
    let is_title = match rows[at].kind {
        RowKind::Title(Word::Examples) => after_examples(rows, at) > at,
        RowKind::Title(Word::Rule) => opens(rows, at + 1),
        _ => opens(rows, at),
    };
    rows[at].at == rows[at - 1].at && !is_title
}

/// Whether a row that is no step belongs to this one before it.
fn belongs(rows: &[Row], step: usize, at: usize) -> bool {
    let (row, before) = (&rows[at], &rows[at - 1]);
    let step_row = &rows[step];
    if row.frame != step_row.frame {
        return false;
    }
    let is_below = at == step + 1;
    let is_leading = step_row.text.trim_end().ends_with(':') && !is_alone(&step_row.text);
    match row.kind {
        RowKind::Text if row.goes_on => true,
        RowKind::Text => {
            let is_deeper = row.depth.is_some() && row.depth > step_row.depth;
            let is_list = row.depth.is_some() && (is_below || before.depth.is_some());
            let is_nested = is_deeper && step_row.depth.is_some();
            let is_awaited = is_alone(&step_row.text) && (is_below || is_list);
            is_nested || is_awaited || (is_leading && is_list)
        }
        RowKind::Table => {
            let next = rows.get(at + 1);
            let is_between = next.is_some_and(|next| matches!(next.kind, RowKind::Step(_)));
            row.goes_on || (is_below && (is_leading || is_between || is_alone(&step_row.text)))
        }
        RowKind::Code => is_below && (is_leading || is_alone(&step_row.text)),
        _ => false,
    }
}

/// The row after the examples that start here, or this one.
fn after_examples(rows: &[Row], at: usize) -> usize {
    let mut end = at;
    while rows
        .get(end)
        .is_some_and(|row| row.kind == RowKind::Title(Word::Examples))
    {
        let below = rows[end + 1..].iter();
        let count = below.take_while(|row| row.kind == RowKind::Table).count();
        if count == 0 {
            break;
        }
        end += 1 + count;
        // What goes on in the same line would get lost alone.
        while end < rows.len() && rows[end].kind == RowKind::Text && rows[end].goes_on {
            end += 1;
        }
    }
    end
}

/// The rows as one text. The word of a step alone goes on in the same line.
pub(super) fn text(rows: &[&Row]) -> String {
    let mut text = String::new();
    for (at, row) in rows.iter().enumerate() {
        let is_step = |row: &Row| matches!(row.kind, RowKind::Step(_));
        let before = at.checked_sub(1).map(|before| rows[before]);
        let is_awaited = before.is_some_and(|before| is_step(before) && is_alone(&before.text));
        let is_entry = row.kind == RowKind::Text && row.depth.is_some() && !row.goes_on;
        if is_awaited && row.kind == RowKind::Text && !is_entry {
            text.push(' ');
        } else if at > 0 {
            text.push('\n');
        }
        text.push_str(if is_entry { "- " } else { "" });
        text.push_str(&row.text);
    }
    text
}
