//! Exemptions of a function or a type that has another name now.

use std::collections::{HashMap, VecDeque};

use super::WeakKind;
use super::collector::text_number;
use super::count::{Placed, only_in, rule_of};
use super::names::declared;
use super::reading::About;
use super::sides::Sides;

type Group<'a> = (usize, WeakKind, &'a str, &'a str);

pub(super) struct Renamed<'a> {
    sides: &'a [Sides],
    /// The names that lost an exemption and are no longer in the file.
    old: HashMap<Group<'a>, VecDeque<&'a str>>,
}

impl<'a> Renamed<'a> {
    pub(super) fn new(old: &'a [Placed<'a>], new: &[Placed], sides: &'a [Sides]) -> Self {
        let mut names: HashMap<Group, VecDeque<&str>> = HashMap::new();
        for i in only_in(old, new) {
            let it = &old[i];
            if let Some(name) = name(it)
                && !sides[it.file]
                    .now
                    .reading
                    .words
                    .contains(&text_number(name))
            {
                names.entry(group(it)).or_default().push_back(name);
            }
        }
        Self { sides, old: names }
    }

    /// The name before and the one now, if this is an old exemption.
    pub(super) fn names(&mut self, it: &'a Placed<'a>) -> Option<(&'a str, &'a str)> {
        let now = name(it)?;
        if self.sides[it.file]
            .was
            .reading
            .words
            .contains(&text_number(now))
        {
            return None;
        }
        let free = self.old.get_mut(&group(it))?;
        Some((free.pop_front()?, now))
    }
}

fn group<'a>(it: &Placed<'a>) -> Group<'a> {
    (it.file, it.mark.kind, it.mark.tool, rule_of(it.mark))
}

fn name<'a>(it: &'a Placed<'a>) -> Option<&'a str> {
    let is_exemption = matches!(it.mark.kind, WeakKind::LintOff | WeakKind::CoverageOut);
    match &it.about {
        About::Code(line) if is_exemption => declared(&line.words),
        _ => None,
    }
}
