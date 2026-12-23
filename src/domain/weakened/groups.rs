//! The groups around tests: `describe`, modules, classes, and the tests that
//! have parts. Two tests can have the same name in different groups.

use std::collections::HashMap;

use super::collector::text_number;

/// A number for a group with all the groups around it.
pub(super) type Group = u64;

/// Where nothing is around it but the file.
pub(super) const TOP: Group = 0;

/// The groups of a file, each with the one around it.
pub(super) type Parents = HashMap<Group, Group>;

/// The code of a group, and a number for its name.
pub(super) struct Range {
    pub from: usize,
    pub to: usize,
    pub name: u64,
}

/// The group around each of these tokens, and all groups.
pub(super) fn groups_at(mut ranges: Vec<Range>, tokens: &[usize]) -> (Vec<Group>, Parents) {
    ranges.sort_by_key(|range| range.from);
    let mut order: Vec<usize> = (0..tokens.len()).collect();
    order.sort_by_key(|&at| tokens[at]);
    let mut parents = Parents::new();
    let mut found = vec![TOP; tokens.len()];
    let mut open: Vec<(usize, Group)> = Vec::new();
    let around = |open: &[(usize, Group)]| open.last().map_or(TOP, |(_, group)| *group);
    let mut ranges = ranges.into_iter().peekable();
    for at in order {
        while let Some(range) = ranges.next_if(|range| range.from <= tokens[at]) {
            while open.pop_if(|(end, _)| *end <= range.from).is_some() {}
            let parent = around(&open);
            let group = text_number(&format!("{parent} {}", range.name));
            parents.insert(group, parent);
            open.push((range.to, group));
        }
        while open.pop_if(|(end, _)| *end <= tokens[at]).is_some() {}
        found[at] = around(&open);
    }
    (found, parents)
}

/// The groups of a file that only have another name now: from the new one to the
/// old one.
#[derive(Default)]
pub(super) struct Renames(HashMap<(usize, Group), Group>);

impl Renames {
    /// Two groups that have the same test. They are one if the old one is gone
    /// and the new one was not there before.
    pub(super) fn add(&mut self, file: usize, old: (Group, &Parents), new: (Group, &Parents)) {
        let ((mut was, old), (mut now, new)) = (old, new);
        while was != now
            && was != TOP
            && now != TOP
            && !new.contains_key(&was)
            && !old.contains_key(&now)
            && !self.0.contains_key(&(file, now))
        {
            self.0.insert((file, now), was);
            was = old.get(&was).copied().unwrap_or(TOP);
            now = new.get(&now).copied().unwrap_or(TOP);
        }
    }

    pub(super) fn old_of(&self, file: usize, group: Group) -> Group {
        self.0.get(&(file, group)).copied().unwrap_or(group)
    }
}
