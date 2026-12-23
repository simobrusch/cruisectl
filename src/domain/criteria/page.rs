//! A description as lines, and the sections in it.

use std::borrow::Cow;
use std::cmp::Reverse;
use std::ops::Range;

use super::parts::{Part, Place, has_nothing_below, places};
use super::scenarios::{Joined, join};
use super::steps::is_scenario;
use super::titles::{Kind, Piece, is_similar, kind_of, kind_of_heading, pieces, text_of};
use super::{CriteriaReading, MOST_TEXT, content};
use crate::domain::Block;

/// More sections than anybody writes, so that reading stays fast. Any others
/// are named.
const MOST_SECTIONS: usize = 200;

pub(super) struct Line<'a> {
    pub block: Cow<'a, Block>,
    pub title: Option<Kind>,
    pub is_quoted: bool,
    /// What stands here instead of the block.
    pub joined: Option<Joined>,
}

impl Line<'_> {
    /// Whether it says what stands below it.
    pub fn is_title(&self) -> bool {
        self.joined.is_none() && self.title.is_some_and(|kind| kind != Kind::Remark)
    }
}

/// The blocks in reading order, without the frames around them.
#[derive(Default)]
pub(super) struct Page<'a> {
    lines: Vec<Line<'a>>,
    /// The lines of each panel, quote and expand. An expand begins with itself,
    /// which stands for its title.
    frames: Vec<Range<usize>>,
}

/// What was read below one title for criteria.
struct Section {
    /// With the title.
    lines: Range<usize>,
    criteria: Vec<String>,
    unread: Vec<String>,
    remarks: Vec<String>,
}

impl<'a> Page<'a> {
    pub fn of(blocks: &'a [Block]) -> Self {
        let mut page = Self::default();
        page.unpack(blocks, false);
        page.join_scenarios();
        page
    }

    fn join_scenarios(&mut self) {
        // The innermost frame of each line. Inner ones come first.
        let mut frames = vec![0; self.lines.len()];
        for (number, frame) in self.frames.iter().enumerate().rev() {
            frames[frame.clone()].fill(number + 1);
        }
        let joined = join(&self.lines, &frames);
        for (line, joined) in self.lines.iter_mut().zip(joined) {
            line.joined = joined;
        }
    }

    fn unpack(&mut self, blocks: &'a [Block], is_quoted: bool) {
        for block in blocks {
            let start = self.lines.len();
            let mut add = |title| {
                self.lines.push(Line {
                    block: Cow::Borrowed(block),
                    title,
                    is_quoted,
                    joined: None,
                });
            };
            match block {
                Block::Quote(inner) => self.unpack(inner, true),
                Block::Panel { blocks: inner, .. } => self.unpack(inner, is_quoted),
                Block::Expand { title, blocks } => {
                    add(kind_of_heading(title));
                    self.unpack(blocks, is_quoted);
                }
                Block::Heading(_, spans) => {
                    add(kind_of_heading(&text_of(spans)));
                    continue;
                }
                Block::Paragraph(spans) => {
                    self.paragraph(pieces(spans), is_quoted);
                    continue;
                }
                Block::Item { spans, .. } => {
                    add(kind_of(&text_of(spans)));
                    continue;
                }
                _ => {
                    add(None);
                    continue;
                }
            }
            self.frames.push(start..self.lines.len());
        }
    }

    fn paragraph(&mut self, pieces: Vec<Piece>, is_quoted: bool) {
        let mut is_after_title = false;
        for Piece { title, spans } in pieces {
            self.lines.push(Line {
                block: Cow::Owned(Block::Paragraph(spans)),
                title,
                // The title says what it is, wherever it stands.
                is_quoted: is_quoted && !is_after_title,
                joined: None,
            });
            is_after_title = title.is_some_and(Kind::is_known);
        }
    }

    /// The lines with a title of this kind.
    pub fn starts(&self, kind: Kind) -> impl Iterator<Item = usize> {
        let lines = self.lines.iter().enumerate();
        lines.filter_map(move |(at, line)| {
            if line.joined.is_some() {
                return None;
            }
            let is_entry = matches!(*line.block, Block::Item { .. });
            (line.title == Some(kind) && !is_entry).then_some(at)
        })
    }

    /// The criteria of all sections with a title of this kind, in their order.
    pub fn read(&self, kind: Kind) -> CriteriaReading {
        let mut sections: Vec<Section> = Vec::new();
        let mut unread = Vec::new();
        for at in self.starts(kind) {
            if sections.last().is_some_and(|last| at < last.lines.end) {
                continue;
            }
            if sections.len() == MOST_SECTIONS {
                unread.push(content::name(&self.lines[at]));
                continue;
            }
            sections.push(self.section(at, kind));
        }
        let above = self.headings_above();
        let is_covered = |at: usize| {
            let next = sections.partition_point(|section| section.lines.start <= at);
            next > 0 && sections[next - 1].lines.contains(&at)
        };
        let outside = self.scenario_headings(&above);
        let outside = outside.filter(|at| !is_covered(*at));
        unread.extend(outside.map(|at| content::name(&self.lines[at])));
        self.merge(sections, unread, &above)
    }

    /// Several sections with criteria are told apart by the name of each.
    fn merge(
        &self,
        sections: Vec<Section>,
        outside: Vec<String>,
        above: &[Option<usize>],
    ) -> CriteriaReading {
        let mut all = CriteriaReading::default();
        let filled = sections.iter().filter(|one| !one.criteria.is_empty());
        let has_groups = filled.count() > 1;
        let texts = sections.iter().flat_map(|section| &section.criteria);
        let mut size: usize = texts.map(String::len).sum();
        for section in sections {
            let at = section.lines.start;
            let name = self.group(at, above).filter(|_| has_groups);
            let name = name.map(|name| name + ": ").unwrap_or_default();
            size = size.saturating_add(name.len().saturating_mul(section.criteria.len()));
            let is_short = size <= MOST_TEXT;
            for (nth, text) in section.criteria.into_iter().enumerate() {
                let name = if is_short || nth == 0 { &name } else { "" };
                all.criteria.push(format!("{name}{text}"));
            }
            all.unread.extend(section.unread);
            all.remarks.extend(section.remarks);
        }
        all.unread.extend(outside);
        if all.criteria.is_empty() {
            // Then nobody has written any yet.
            all.unread.retain(|name| !content::is_open(name));
        }
        all
    }

    /// What tells this section from the others: its own title if that says more,
    /// or else the heading above it.
    fn group(&self, at: usize, above: &[Option<usize>]) -> Option<String> {
        let line = &self.lines[at];
        let title = content::text(line);
        let start = title.split(':').next().unwrap_or_default();
        // The criteria can go on in the same line.
        let is_usual = matches!(*line.block, Block::Paragraph(_)) && kind_of(start).is_some();
        if is_similar(&title) && !is_usual {
            return Some(content::name(line));
        }
        above[at].map(|above| content::name(&self.lines[above]))
    }

    /// The heading that each line stands below.
    fn headings_above(&self) -> Vec<Option<usize>> {
        let mut open: Vec<(u8, usize)> = Vec::new();
        let lines = self.lines.iter().enumerate();
        let above = lines.map(|(at, line)| {
            let Block::Heading(level, _) = *line.block else {
                return open.last().map(|(_, at)| *at);
            };
            while open.pop_if(|(other, _)| *other >= level).is_some() {}
            let above = open.last().map(|(_, at)| *at);
            open.push((level, at));
            above
        });
        above.collect()
    }

    /// The headings with a scenario, except below one for what isn't wanted.
    fn scenario_headings(&self, above: &[Option<usize>]) -> impl Iterator<Item = usize> {
        let is_unwanted = |at: usize| {
            let mut headings = std::iter::successors(above[at], |at| above[*at]);
            headings.any(|at| self.lines[at].title == Some(Kind::Unwanted))
        };
        let lines = self.lines.iter().enumerate();
        lines.filter_map(move |(at, line)| {
            let is_heading = matches!(*line.block, Block::Heading(..));
            let has_scenario = content::stops(line).is_some() && line.joined.is_some();
            (is_heading && has_scenario && !is_unwanted(at)).then_some(at)
        })
    }

    /// What can count without any title for criteria.
    pub fn without_section(&self) -> CriteriaReading {
        let mut found = CriteriaReading::default();
        for at in self.scenario_headings(&self.headings_above()) {
            let line = &self.lines[at];
            let joined = line.joined.iter().filter(|_| !line.is_quoted);
            let texts = joined.flat_map(Joined::results).map(String::from);
            found.criteria.extend(texts);
            found.unread.extend(content::names(line));
        }
        found
    }

    /// The section below the title in this line.
    fn section(&self, at: usize, kind: Kind) -> Section {
        // Inner frames come first.
        let around = self.frames.iter().filter(|frame| frame.contains(&at));
        let mut around = around.enumerate().map(|(nth, frame)| {
            // All that an expand with the name holds belongs to it. It is the
            // innermost frame around itself; one that merely starts with it isn't.
            let is_named = nth == 0 && matches!(*self.lines[at].block, Block::Expand { .. });
            self.read_below(at, frame.end, is_named, kind)
        });
        let found = around.find(|section| !section.criteria.is_empty());
        found.unwrap_or_else(|| self.read_below(at, self.lines.len(), false, kind))
    }

    fn read_below(&self, at: usize, end: usize, is_whole: bool, kind: Kind) -> Section {
        let below = self.below(at, end, is_whole);
        let lines = at..at + 1 + below.len();
        let section = read(&below, kind, lines);
        let title = &self.lines[at];
        if below.is_empty() && is_similar(&content::text(title)) {
            // It can be all that somebody wrote.
            let remarks = vec![content::name(title)];
            return Section { remarks, ..section };
        }
        section
    }

    /// The lines of the section that starts here and goes at most to `end`.
    /// `is_whole` if the title is that of an expand around them.
    fn below(&self, at: usize, end: usize, is_whole: bool) -> Vec<(Place, &Line<'a>)> {
        let start = &self.lines[at];
        let is_end = |line: &Line| match (&*start.block, &*line.block) {
            // It belongs to the criteria, whatever its level is.
            (Block::Heading(..), Block::Heading(_, name)) if is_scenario(&text_of(name)) => false,
            _ if line.joined.is_some() => false,
            (Block::Heading(title, _), Block::Heading(level, _)) => level <= title,
            (_, Block::Heading(..)) => !is_whole,
            _ => false,
        };
        let first = at + 1;
        let lines = &self.lines[first..end];
        let end = lines.iter().position(is_end).unwrap_or(lines.len());
        let lines = &lines[..end];
        let inside = |frame: &&Range<usize>| frame.start >= first && frame.start < first + end;
        let frames = self.frames.iter().filter(inside);
        let mut frames: Vec<_> = frames
            .map(|frame| frame.start - first..frame.end - first)
            .collect();
        frames.sort_by_key(|frame| (frame.start, Reverse(frame.end)));
        places(start, lines, &frames)
            .into_iter()
            .zip(lines)
            .collect()
    }

    /// A title for acceptance criteria that looks like any other text.
    pub fn plain_title(&self) -> Option<String> {
        let is_one = |line: &str| kind_of(line) == Some(Kind::Acceptance);
        let mut lines = self.lines.iter();
        let line = lines.find(|line| match &*line.block {
            Block::Paragraph(spans) if line.title.is_none() => text_of(spans).lines().any(is_one),
            _ => false,
        })?;
        Some(content::name(line))
    }
}

/// What the lines of a section say.
fn read(below: &[(Place, &Line)], kind: Kind, lines: Range<usize>) -> Section {
    let of = |parts: &[Part]| {
        let lines = below.iter().enumerate();
        let lines = lines.filter(|(_, (place, _))| parts.contains(&place.part));
        let (at, lines): (Vec<_>, Vec<_>) = lines.map(|(at, (_, line))| (at, *line)).unzip();
        (at, content::read(&lines, kind))
    };
    let (mut at, mut found) = of(&[Part::Own]);
    let has_own = !found.criteria.is_empty();
    if below.iter().any(|(place, _)| place.part == Part::General) {
        (at, found) = of(&[Part::Own, Part::General]);
    }
    let mut left = found.left.into_iter().peekable();
    let mut section = Section {
        lines,
        criteria: if has_own { found.criteria } else { Vec::new() },
        unread: Vec::new(),
        remarks: Vec::new(),
    };
    // The title of the last closed part that was named, and whether it stops.
    let mut last = None;
    for (number, (place, line)) in below.iter().enumerate() {
        if let Some(title) = place.title {
            let known: Option<(usize, bool)> = last.filter(|(other, _)| *other == title);
            let stops = left_in(place.part, below[title].1, line, has_own);
            // A further line can only make the part stop the story.
            let is_new = |stops: &bool| known.is_none_or(|(_, known)| *stops && !known);
            if let Some(stops) = stops.filter(is_new) {
                if known.is_some() {
                    section.remarks.pop();
                }
                section.add(vec![content::name(below[title].1)], stops);
                last = Some((title, stops));
            }
            continue;
        }
        let mut names = Vec::new();
        while let Some(found) = left.next_if(|left| at[left.at] == number) {
            names.push((found.names, found.stops));
        }
        if has_nothing_below(line, below.get(number + 1).map(|(_, line)| *line)) {
            names.push((vec![content::name(line)], false));
        }
        for (names, stops) in names {
            section.add(names, stops);
            last = None;
        }
    }
    section
}

/// Whether a line in a closed part stops the story. `None` if nobody has to know
/// about it.
fn left_in(part: Part, title: &Line, line: &Line, has_own: bool) -> Option<bool> {
    let stops = content::stops(line);
    let is_usual = title.title == Some(Kind::DefinitionOfDone) && !has_own;
    match part {
        Part::Aside if title.title == Some(Kind::Unwanted) || is_usual => None,
        Part::Aside => stops.filter(|stops| *stops).map(|_| false),
        _ => stops,
    }
}

impl Section {
    fn add(&mut self, names: Vec<String>, stops: bool) {
        if stops {
            self.unread.extend(names);
        } else {
            self.remarks.extend(names);
        }
    }
}
