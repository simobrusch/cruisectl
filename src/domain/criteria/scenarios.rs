//! Joins the steps of a scenario, so that all of it is one criterion.
//!
//! "Given" or the title of a scenario opens one, "When" only if a "Then" comes
//! after it. It ends at whatever is no step, at a "Given" after another kind of
//! step, and at a "When" after a "Then".

use std::ops::Range;

use super::MOST_TEXT;
use super::page::Line;
use super::rows::{Row, RowKind, rows_of, rows_of_code};
use super::runs::{Run, background, opens, scenario, text};
use super::steps::{Word, is_scenario_code};
use crate::domain::Block;

pub(super) struct Scenario {
    pub text: String,
    /// Without a "Then" nobody knows what should happen.
    pub has_result: bool,
    /// The number of the background, and where its steps belong in the text.
    background: Option<(usize, usize)>,
}

impl Scenario {
    fn new(text: String, has_result: bool) -> Self {
        Self {
            text,
            has_result,
            background: None,
        }
    }
}

/// What stands instead of the lines of scenarios.
#[derive(Default)]
pub(super) struct Joined {
    /// They are at the first line of the scenario. The other ones have none.
    pub scenarios: Vec<Scenario>,
    pub is_code: bool,
    /// Whether the title of a scenario or of a group of them stood here.
    pub is_title: bool,
    /// Whether it stands between two steps and is none.
    pub is_between: bool,
}

impl Joined {
    pub fn results(&self) -> impl Iterator<Item = &str> {
        let scenarios = self.scenarios.iter().filter(|one| one.has_result);
        scenarios.map(|one| one.text.trim())
    }

    pub fn has_result(&self) -> bool {
        self.results().next().is_some()
    }
}

struct Background {
    title: String,
    steps: String,
    /// The line.
    at: usize,
    uses: usize,
    /// The heading around it: the next one of this level is the end.
    level: u8,
}

/// What was joined for each line. `frames` says which frame each line is in.
pub(super) fn join(lines: &[Line], frames: &[usize]) -> Vec<Option<Joined>> {
    let mut rows = Vec::new();
    for (at, line) in lines.iter().enumerate() {
        rows.extend(rows_of(line, at, frames[at]));
    }
    let mut joiner = Joiner {
        joined: lines.iter().map(|_| None).collect(),
        backgrounds: Vec::new(),
        open: None,
        level: 0,
    };
    joiner.read(&rows, lines, false);
    joiner.add_backgrounds(rows.iter().map(|row| row.text.len()).sum());
    joiner.joined
}

struct Joiner {
    joined: Vec<Option<Joined>>,
    backgrounds: Vec<Background>,
    /// The number of the background that holds here.
    open: Option<usize>,
    /// Of the last heading that belongs to no scenario.
    level: u8,
}

impl Joiner {
    fn read(&mut self, rows: &[Row], lines: &[Line], is_code: bool) {
        let mut at = 0;
        let mut last_end = 0;
        let mut lost = Vec::new();
        while let Some(row) = rows.get(at) {
            let is_start = is_code || at == last_end || !row.goes_on;
            let end = if is_start {
                self.open(rows, at, is_code)
            } else {
                None
            };
            if let Some(end) = end {
                (at, last_end) = (end, end);
                continue;
            }
            if let Block::Heading(level, _) = &*lines[row.at].block
                && !is_code
            {
                self.heading(*level);
            }
            if is_code && matches!(row.kind, RowKind::Step(_)) {
                lost.push(at);
            }
            if row.kind == RowKind::Code
                && let Block::Code { text, .. } = &*lines[row.at].block
                && is_scenario_code(text)
            {
                self.read(&rows_of_code(text, row.at), lines, true);
            }
            at += 1;
        }
        // Beside a scenario, nobody else reads these steps.
        for row in lost.into_iter().map(|at| &rows[at]) {
            if let Some(joined) = &mut self.joined[row.at] {
                let text = row.text.trim().into();
                joined.scenarios.push(Scenario::new(text, false));
            }
        }
    }

    fn heading(&mut self, level: u8) {
        self.level = level;
        let backgrounds = &self.backgrounds;
        self.open = self.open.filter(|open| level > backgrounds[*open].level);
    }

    /// Joins what starts in this row, and gives the row after it.
    fn open(&mut self, rows: &[Row], at: usize, is_code: bool) -> Option<usize> {
        let row = &rows[at];
        if row.kind == RowKind::Title(Word::Rule) && opens(rows, at + 1) {
            self.take(rows, at..at + 1, &[], is_code);
            return Some(at + 1);
        }
        if let Some(run) = background(rows, at) {
            self.take(rows, at..run.end, &run.between, is_code);
            self.open = Some(self.backgrounds.len());
            self.backgrounds.push(Background {
                title: row.text.trim().into(),
                steps: text(&kept(rows, run.steps.clone(), &run)),
                at: row.at,
                uses: 0,
                level: self.level,
            });
            return Some(run.end);
        }
        let run = scenario(rows, at)?;
        let title = run.title.map(|title| title..run.steps.start);
        let title = title.map(|title| text(&kept(rows, title, &run)) + "\n");
        let title = title.unwrap_or_default();
        let steps = text(&kept(rows, run.steps.start..run.end, &run));
        let found = Scenario {
            background: self.open.map(|open| (open, title.len())),
            ..Scenario::new(title + &steps, run.has_result)
        };
        if let Some(open) = self.open {
            self.backgrounds[open].uses += 1;
        }
        self.take(rows, at..run.end, &run.between, is_code);
        if let Some(joined) = &mut self.joined[row.at] {
            joined.scenarios.push(found);
        }
        Some(run.end)
    }

    /// Replaces the lines of these rows.
    fn take(&mut self, all: &[Row], rows: Range<usize>, between: &[usize], is_code: bool) {
        let first = &all[rows.start];
        for number in rows {
            let joined = self.joined[all[number].at].get_or_insert_with(Joined::default);
            joined.is_code |= is_code;
            joined.is_between |= between.binary_search(&number).is_ok();
        }
        if let Some(joined) = &mut self.joined[first.at] {
            joined.is_title |= matches!(first.kind, RowKind::Title(_));
        }
    }

    /// Puts the steps of each background into its scenarios. If that makes too
    /// much text, each stands only once, before the first of them.
    fn add_backgrounds(&mut self, size: usize) {
        let copies = self.backgrounds.iter();
        let copies = copies.map(|one| one.steps.len().saturating_mul(one.uses));
        let is_short = copies.fold(size, usize::saturating_add) <= MOST_TEXT;
        let mut is_told = vec![false; self.backgrounds.len()];
        for joined in self.joined.iter_mut().flatten() {
            let mut scenarios = Vec::with_capacity(joined.scenarios.len());
            for mut scenario in std::mem::take(&mut joined.scenarios) {
                if let Some((number, place)) = scenario.background {
                    let Background { title, steps, .. } = &self.backgrounds[number];
                    if is_short {
                        scenario.text.insert_str(place, &format!("{steps}\n"));
                    } else if !std::mem::replace(&mut is_told[number], true) {
                        let text = format!("{title} (applies to every scenario)\n{steps}");
                        scenarios.push(Scenario::new(text, true));
                    }
                }
                scenarios.push(scenario);
            }
            joined.scenarios = scenarios;
        }
        // Steps that came before no scenario must not get lost.
        for unused in self.backgrounds.iter().filter(|one| one.uses == 0) {
            if let Some(joined) = &mut self.joined[unused.at] {
                let text = format!("{}\n{}", unused.title, unused.steps);
                joined.scenarios.push(Scenario::new(text, false));
            }
        }
    }
}

/// These rows without what only stands between the steps.
fn kept<'a>(all: &'a [Row], rows: Range<usize>, run: &Run) -> Vec<&'a Row> {
    let is_kept = |number: &usize| run.between.binary_search(number).is_err();
    rows.filter(is_kept).map(|number| &all[number]).collect()
}
