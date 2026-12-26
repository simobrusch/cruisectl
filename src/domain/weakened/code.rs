//! Compares source files: their tests, and the markers in them.

use std::collections::{HashMap, HashSet};

use super::groups::Group;
use super::modules::{Gone, Target, lost};
use super::moved::{Found, Pairs, pair};
use super::sides::{Side, Sides, language_of};
use super::{FilePair, Judged, Note, NoteKind, Rules, Text, WeakKind, Weakened, words, work};

/// How many lines above a test can belong to it.
const MAX_MARKS: usize = 50;

/// The findings in source files. A test can move from one file to another, so
/// all files are compared at once and before anybody asks for one.
pub(super) struct Code {
    judged: HashMap<String, Judged>,
}

impl Code {
    pub(super) fn new(files: &[FilePair]) -> Self {
        let mut judged = vec![Judged::default(); files.len()];
        let sides: Vec<_> = Sides::of_all(files)
            .into_iter()
            .zip(&mut judged)
            .map(|(sides, judged)| {
                sides.unwrap_or_else(|unreadable| {
                    judged.weakened.push(*unreadable);
                    Sides::default()
                })
            })
            .collect();
        let compared = Compared::new(files, &sides);
        compared.gone_tests(&mut judged);
        compared.kept_checks(&mut judged);
        compared.marks(&mut judged);
        compared.modules(&mut judged);
        compared.examples(&mut judged);
        let mut by_path: HashMap<String, Judged> = HashMap::new();
        for (file, judged) in files.iter().zip(judged) {
            let all = by_path.remove(&file.path).unwrap_or_default().and(judged);
            by_path.insert(file.path.clone(), all);
        }
        Self { judged: by_path }
    }
}

impl Rules for Code {
    fn applies(&self, path: &str) -> bool {
        language_of(path).is_some()
    }

    fn judge(&self, file: &FilePair, _all: &[FilePair]) -> Judged {
        self.judged.get(&file.path).cloned().unwrap_or_default()
    }
}

/// All files, with their tests matched.
pub(super) struct Compared<'a> {
    pub files: &'a [FilePair],
    pub sides: &'a [Sides],
    pub old: Vec<Found<'a>>,
    pub new: Vec<Found<'a>>,
    pub pairs: Pairs,
    /// The tests that were there before: file and token, or file, group and name.
    pub kept: Vec<(usize, usize)>,
    pub kept_names: HashSet<(usize, Group, &'a str)>,
}

impl<'a> Compared<'a> {
    fn new(files: &'a [FilePair], sides: &'a [Sides]) -> Self {
        let old = tests(sides, |i| (&sides[i].was, false));
        let new = tests(sides, |i| {
            let had_tests = !sides[i].was.reading.tests.is_empty();
            let is_known = had_tests && files[i].path_before() == files[i].path;
            (&sides[i].now, is_known)
        });
        let pairs = pair(&old, &new);
        let kept_names = new.iter().zip(&pairs.old_of);
        let kept_names = kept_names
            .filter(|(_, old)| old.is_some())
            .map(|(new, _)| (new.file, new.test.group, &*new.test.name))
            .collect();
        Self {
            kept: Self::kept_tests(&new, &pairs),
            kept_names,
            files,
            sides,
            old,
            new,
            pairs,
        }
    }

    fn gone_tests(&self, judged: &mut [Judged]) {
        let left_new: HashMap<_, _> = self
            .new
            .iter()
            .zip(&self.pairs.old_of)
            .filter(|(_, old)| old.is_none())
            .map(|(new, _)| ((new.language, &new.test.name), new))
            .collect();
        let mut gone: Vec<Vec<&Found>> = self.files.iter().map(|_| Vec::new()).collect();
        for (old, new) in self.old.iter().zip(&self.pairs.new_of) {
            if new.is_none() {
                gone[old.file].push(old);
            }
        }
        let mut texts = OldTexts::new(self);
        for ((file, gone), judged) in self.files.iter().zip(gone).zip(judged) {
            if file.now.is_none() && gone.len() > 1 {
                judged.weakened.push(gone_file(file, &gone));
                continue;
            }
            for old in gone {
                let name = &old.test.name;
                let elsewhere = left_new.get(&(old.language, name));
                let elsewhere =
                    elsewhere.map(|new| (self.files[new.file].path.as_str(), new.print()));
                let text = words::gone(name, elsewhere.as_ref().map(|(path, _)| *path));
                // Moved to where no runner looks, and gone altogether, are two changes.
                let (path, print) = elsewhere.unwrap_or_default();
                let place = [&old.print(), path, &print].join("\n");
                let gone = Weakened::new(WeakKind::TestGone, &file.path, [name, ""], &place);
                judged.weakened.push(
                    gone.at_old(old.test.line)
                        .showing(texts.of(old), "")
                        .saying(text),
                );
            }
        }
    }

    /// For each file where the tests start that were there before.
    fn kept_tests(new: &[Found], pairs: &Pairs) -> Vec<(usize, usize)> {
        let kept = new.iter().zip(&pairs.old_of);
        let mut kept: Vec<_> = kept
            .filter(|(_, old)| old.is_some())
            .map(|(new, _)| (new.file, new.test.span.0))
            .collect();
        kept.sort_unstable();
        kept
    }

    /// Files with tests that no `mod` of Rust names any more.
    fn modules(&self, judged: &mut [Judged]) {
        let of = |side: fn(&Sides) -> &Side, path: fn(&FilePair) -> &str| -> Vec<_> {
            let files = self.files.iter().zip(self.sides);
            files
                .map(|(file, it)| (path(file), &side(it).reading.modules[..]))
                .collect()
        };
        let old = of(|it| &it.was, FilePair::path_before);
        let new = of(|it| &it.now, |file| &file.path);
        let kept: HashSet<&str> = self
            .files
            .iter()
            .filter(|file| file.was.is_some() && file.now.is_some())
            .filter(|file| file.path_before() == file.path)
            .map(|file| file.path.as_str())
            .collect();
        for Gone {
            at: (file, i),
            is_sure,
        } in lost(&old, &new, &self.targets(), &kept)
        {
            let module = &old[file].1[i];
            if !is_sure {
                judged[file].notes.push(Note {
                    kind: NoteKind::Unsure,
                    path: self.files[file].path.clone(),
                    line: None,
                    words: words::module_unknown(&module.name),
                });
                continue;
            }
            let (path, text) = (&self.files[file].path, format!("mod {};", module.name));
            let gone = Weakened::new(WeakKind::TestGone, path, [&text, ""], "mod");
            let words = words::module(&module.name);
            judged[file]
                .weakened
                .push(gone.at_old(module.line).saying(words));
        }
    }

    /// Where the tests of each file are now.
    fn targets(&self) -> HashMap<&str, Target> {
        let mut now: Vec<Vec<String>> = self.files.iter().map(|_| Vec::new()).collect();
        let had_tests: HashSet<usize> = self.old.iter().map(|old| old.file).collect();
        for (old, new) in self.old.iter().zip(&self.pairs.new_of) {
            if let Some(new) = new {
                let path = &self.files[self.new[*new].file].path;
                if now[old.file].last() != Some(path) {
                    now[old.file].push(path.clone());
                }
            }
        }
        let files = self.files.iter().zip(now).enumerate();
        files
            .map(|(i, (file, moved))| {
                let is_gone = file.now.is_none();
                let now = if is_gone {
                    moved
                } else {
                    vec![file.path.clone()]
                };
                let had_tests = had_tests.contains(&i);
                let target = Target {
                    now,
                    is_gone,
                    had_tests,
                };
                (file.path_before(), target)
            })
            .collect()
    }
}

fn gone_file(file: &FilePair, gone: &[&Found]) -> Weakened {
    let names: Vec<&str> = gone.iter().map(|old| &*old.test.name).collect();
    let prints: Vec<String> = gone.iter().map(|old| old.print()).collect();
    let place = format!("file\n{}", prints.join("\n"));
    let texts = [&*names.join(", "), ""];
    let gone = Weakened::new(WeakKind::TestGone, &file.path, texts, &place);
    let gone = gone.saying(words::all_gone(&names));
    match &file.was {
        Some(Text::Whole(text)) => gone.showing(text, ""),
        _ => gone,
    }
}

/// The old tests as they are written. Each file is only read once.
pub(super) struct OldTexts<'a> {
    files: &'a [FilePair],
    /// For each file, the first token and the line of its tests.
    tests: HashMap<usize, Vec<(usize, u32)>>,
    /// Where the lines of a file start.
    lines: HashMap<usize, Vec<usize>>,
}

impl<'a> OldTexts<'a> {
    pub(super) fn new(compared: &Compared<'a>) -> Self {
        let mut tests: HashMap<usize, Vec<(usize, u32)>> = HashMap::new();
        for old in &compared.old {
            let start = (old.test.span.0, old.test.line);
            tests.entry(old.file).or_default().push(start);
        }
        for tests in tests.values_mut() {
            tests.sort_unstable();
        }
        Self {
            files: compared.files,
            tests,
            lines: HashMap::new(),
        }
    }

    /// The lines of a test, up to the next one that isn't a part of it.
    pub(super) fn of(&mut self, old: &Found) -> &'a str {
        let Some(Text::Whole(text)) = &self.files[old.file].was else {
            return "";
        };
        let lines = self.lines.entry(old.file).or_insert_with(|| {
            let after = text.match_indices('\n').map(|(at, _)| at + 1);
            std::iter::once(0).chain(after).collect()
        });
        let place = |line: u32| {
            let at = (line as usize).saturating_sub(1);
            with_marks(text, lines.get(at).copied().unwrap_or(text.len()))
        };
        let tests = self.tests.get(&old.file).map_or(&[][..], Vec::as_slice);
        let after = tests.partition_point(|(start, _)| *start < old.test.span.1);
        let after = tests
            .get(after)
            .map(|(_, line)| *line.max(&(old.test.line + 1)));
        let start = place(old.test.line);
        &text[start..after.map_or(text.len(), place).max(start)]
    }
}

/// The attributes, annotations and comments right above a place belong to it.
fn with_marks(text: &str, at: usize) -> usize {
    let marks = ["#", "@", "//", "/*", "*"];
    let is_mark = |line: &&str| marks.iter().any(|mark| line.trim_start().starts_with(mark));
    let above = text[..at].split_inclusive('\n').rev().take(MAX_MARKS);
    let above = above.inspect(|_| work::add(1));
    at - above.take_while(is_mark).map(str::len).sum::<usize>()
}

fn tests<'a>(sides: &'a [Sides], side: impl Fn(usize) -> (&'a Side, bool)) -> Vec<Found<'a>> {
    let mut found = Vec::new();
    for file in 0..sides.len() {
        let (side, is_known) = side(file);
        let Some(language) = side.language else {
            continue;
        };
        found.extend(side.reading.tests.iter().map(|test| Found {
            file,
            language,
            place: side.place,
            is_known,
            test,
        }));
    }
    found
}
