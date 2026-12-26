//! Judges the markers: which are new, which reach further, and which checks are
//! gone.

use std::collections::{HashMap, HashSet};
use std::rc::Rc;

use super::along::Along;
use super::code::Compared;
use super::collector::{WHOLE, text_number};
use super::count::{Placed, only_in, reaching_more};
use super::groups::{Group, Renames};
use super::names::declared;
use super::python_skip::TAG;
use super::ranges::{Ranges, is_wide};
use super::reading::{About, Effect, Mark};
use super::renamed::Renamed;
use super::sides::{Side, Sides};
use super::{Judged, Note, NoteKind, Weakened, words};

/// The markers of all files on both sides.
struct Marks<'a> {
    old: Vec<Placed<'a>>,
    new: Vec<Placed<'a>>,
    old_guards: Vec<Placed<'a>>,
    new_guards: Vec<Placed<'a>>,
}

enum Verdict {
    Nothing,
    Note(NoteKind, String),
    Finding,
}

impl<'a> Compared<'a> {
    pub(super) fn marks(&self, judged: &mut [Judged]) {
        let (old, new) = (self.old_marks(), self.new_marks());
        let weakens = |marks: &[Placed<'a>]| with(marks, |it| it.effect != Effect::Guards);
        let guards = |marks: &[Placed<'a>]| with(marks, |it| it.effect == Effect::Guards);
        let marks = Marks {
            old: weakens(&old),
            new: weakens(&new),
            old_guards: guards(&old),
            new_guards: guards(&new),
        };
        let lost = only_in(&marks.old_guards, &marks.new_guards);
        let mut along = Along::new(self, &old, &new);
        self.exemptions(&marks, &mut along, judged);
        self.guards(&marks, &lost, &mut along, judged);
    }

    /// Markers that take a check away.
    fn exemptions(&self, marks: &Marks<'a>, along: &mut Along<'a>, judged: &mut [Judged]) {
        let Marks { old, new, .. } = marks;
        // What the new marker takes the place of.
        let before: HashMap<_, _> = old
            .iter()
            .map(|it| {
                let Mark { kind, tool, .. } = it.mark;
                ((it.file, *kind, *tool, &it.about, it.group()), it.mark)
            })
            .collect();
        let stay: HashSet<(usize, &About, Group, &str)> = new
            .iter()
            .map(|it| (it.file, &it.about, it.group(), &*it.mark.text))
            .collect();
        let readings = |side: fn(&Sides) -> &Side| {
            let all = self.sides.iter().map(|it| &side(it).reading);
            all.collect::<Vec<_>>()
        };
        let ranges = Ranges::new(old, new, readings(|it| &it.was), readings(|it| &it.now));
        let mut renamed = Renamed::new(old, new, self.sides);
        for i in ranges.grown(new) {
            let it = &new[i];
            let words = words::grown(it.mark);
            judged[it.file]
                .notes
                .push(self.note(it, NoteKind::Unsure, words));
        }
        for i in reaching_more(new, old, &ranges) {
            let it = &new[i];
            let Placed {
                file, mark, about, ..
            } = it;
            if along.came(it) {
                continue;
            }
            match self.verdict(it, &mut renamed) {
                Verdict::Nothing => continue,
                Verdict::Note(kind, words) => {
                    judged[*file].notes.push(self.note(it, kind, words));
                    continue;
                }
                Verdict::Finding => {}
            }
            let was = before.get(&(*file, mark.kind, mark.tool, about, it.group()));
            let is_known = was.is_some_and(|was| was.text == mark.text);
            let stays = |text: &str| stay.contains(&(*file, about, it.group(), text));
            let was = was.filter(|was| !stays(&was.text));
            let found = self.finding(*file, mark, [was.copied(), Some(mark)]);
            judged[*file].weakened.push(if is_known && is_wide(it) {
                found.saying(words::reaches_further(mark))
            } else {
                found
            });
        }
    }

    /// What a new marker is that came from nowhere.
    fn verdict(&self, it: &'a Placed<'a>, renamed: &mut Renamed<'a>) -> Verdict {
        let Placed { file, mark, .. } = it;
        // A table that had cases in this file has lost them.
        let full = &self.sides[*file].was.reading.full;
        let is_emptied = mark
            .table
            .as_ref()
            .is_some_and(|table| full.contains(table));
        if mark.effect == Effect::Unsure && !is_emptied {
            return Verdict::Note(NoteKind::Unsure, words::unsure(mark));
        }
        if let Some((was, now)) = renamed.names(it) {
            let words = words::exemption_moved(mark, was, now);
            return Verdict::Note(NoteKind::ExemptionMoved, words);
        }
        let is_new_test = self.is_of_new_tests(*file, mark);
        if mark.tool == TAG && is_new_test {
            Verdict::Nothing
        } else if mark.tool == TAG {
            Verdict::Note(NoteKind::TestTagged, words::tagged(mark))
        } else if mark.is_conditional() && is_new_test {
            Verdict::Note(NoteKind::NewTestConditional, words::new_test(mark))
        } else {
            Verdict::Finding
        }
    }

    /// Markers that asked for a check, and are gone.
    fn guards(
        &self,
        marks: &Marks<'a>,
        lost: &[usize],
        along: &mut Along<'a>,
        judged: &mut [Judged],
    ) {
        let mut ranks: HashMap<(usize, &str), usize> = HashMap::new();
        for Placed { file, mark, .. } in &marks.new_guards {
            let highest = ranks.entry((*file, &mark.rule)).or_default();
            *highest = rank(mark.tool).max(*highest);
        }
        let lost = lost.iter().map(|&i| &marks.old_guards[i]);
        for it in lost {
            let Placed { file, mark, .. } = it;
            // A stricter level can take the place of the old one.
            let is_replaced = ranks.get(&(*file, &mark.rule)) >= Some(&rank(mark.tool));
            if !is_replaced && self.is_still_there(it) && !along.left(it) {
                let found = self
                    .finding(*file, mark, [Some(mark), None])
                    .at_old(mark.line);
                judged[*file].weakened.push(found);
            }
        }
    }

    fn note(&self, it: &Placed, kind: NoteKind, words: String) -> Note {
        Note {
            kind,
            path: self.files[it.file].path.clone(),
            line: Some(it.mark.line),
            words,
        }
    }

    /// A condition on a test that did not exist takes nothing away. The same
    /// holds for a group or a file in which no test was there before.
    fn is_of_new_tests(&self, file: usize, mark: &Mark) -> bool {
        let is_kept = |(from, to): (usize, usize)| {
            let first = self.kept.partition_point(|at| *at < (file, from));
            self.kept.get(first).is_some_and(|at| *at < (file, to))
        };
        match (&mark.about, mark.range) {
            (About::Test(name), _) => !self.kept_names.contains(&(file, mark.group, name)),
            (_, Some(range)) => !is_kept(range),
            _ => self.files[file].was.is_none() && !is_kept(WHOLE),
        }
    }

    /// Whether the code that a check was for is still in the file.
    fn is_still_there(&self, it: &Placed) -> bool {
        let now = &self.sides[it.file].now;
        let words = &now.reading.words;
        now.language.is_some()
            && match &it.about {
                About::Code(line) if it.mark.range.is_none() => {
                    declared(&line.words).is_none_or(|name| words.contains(&text_number(name)))
                }
                _ => true,
            }
    }

    fn finding(&self, file: usize, mark: &Mark, sides: [Option<&Mark>; 2]) -> Weakened {
        let about = match &mark.about {
            About::Test(name) => name,
            About::Code(code) => &code.words,
            About::File => "",
        };
        let place = [mark.tool, &mark.rule, about].join("\n");
        let texts = sides.map(|mark| mark.map_or("", |mark| &mark.text));
        let [was, now] = sides.map(|mark| mark.map_or("", Mark::shown));
        Weakened::new(mark.kind, &self.files[file].path, texts, &place)
            .showing(was, now)
            .at(Some(mark.line))
            .saying(words::marker(mark))
    }

    fn old_marks(&self) -> Vec<Placed<'a>> {
        let marks = |(file, sides): (usize, &'a Sides)| {
            sides.was.reading.marks.iter().map(move |mark| Placed {
                file,
                mark,
                about: mark.about.clone(),
                group: mark.group,
            })
        };
        self.sides.iter().enumerate().flat_map(marks).collect()
    }

    /// The marks of a renamed test or group get its old name, so that they are
    /// the same as before.
    fn new_marks(&self) -> Vec<Placed<'a>> {
        let mut names: HashMap<(usize, Group, &str), &Rc<str>> = HashMap::new();
        let mut groups = Renames::default();
        for (new, old) in self.new.iter().zip(&self.pairs.old_of) {
            let Some(old) = old.map(|old| &self.old[old]) else {
                continue;
            };
            if old.file == new.file {
                let sides = &self.sides[new.file];
                let was = (old.test.group, &sides.was.reading.groups);
                groups.add(new.file, was, (new.test.group, &sides.now.reading.groups));
                names.insert((new.file, new.test.group, &new.test.name), &old.test.name);
            }
        }
        let mut marks = Vec::new();
        for (file, sides) in self.sides.iter().enumerate() {
            for mark in &sides.now.reading.marks {
                if mark.effect == Effect::WeakensOldTests && self.is_of_new_tests(file, mark) {
                    continue;
                }
                let old_name = match &mark.about {
                    About::Test(name) => names.get(&(file, mark.group, name)).copied(),
                    _ => None,
                };
                let about = old_name
                    .map_or_else(|| mark.about.clone(), |name| About::Test(Rc::clone(name)));
                let group = groups.old_of(file, mark.group);
                marks.push(Placed {
                    file,
                    mark,
                    about,
                    group,
                });
            }
        }
        marks
    }
}

/// How strict a level of Rust is.
fn rank(tool: &str) -> usize {
    match tool {
        "forbid" => 3,
        "deny" => 2,
        _ => 1,
    }
}

fn with<'a>(marks: &[Placed<'a>], fits: impl Fn(&Mark) -> bool) -> Vec<Placed<'a>> {
    marks
        .iter()
        .filter(|it| fits(it.mark))
        .map(|it| Placed {
            about: it.about.clone(),
            ..*it
        })
        .collect()
}
