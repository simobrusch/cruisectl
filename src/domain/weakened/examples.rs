//! Compares the examples in the documentation of Rust.

use std::collections::{HashMap, HashSet, VecDeque};
use std::hash::Hash;

use super::code::Compared;
use super::collector::text_number;
use super::doc_tests::{Example, Level};
use super::{Judged, Note, NoteKind, WeakKind, Weakened, words};

/// An example and its file.
#[derive(Clone, Copy)]
struct Found<'a> {
    file: usize,
    example: &'a Example,
}

impl Compared<'_> {
    /// Examples that are checked less than before. A new one takes nothing away.
    pub(super) fn examples(&self, judged: &mut [Judged]) {
        let (old, new) = (self.all_examples(false), self.all_examples(true));
        let new_of = pair(&old, &new);
        // New ones that nobody runs, by their file and item.
        let paired: HashSet<usize> = new_of.iter().flatten().copied().collect();
        let left = new.iter().enumerate().filter(|(i, _)| !paired.contains(i));
        let is_off: HashSet<_> = left
            .filter(|(_, it)| it.example.level == Level::Nothing)
            .map(|(_, it)| (it.file, it.example.name()))
            .collect();
        let mut noted = HashSet::new();
        for (was, now) in old.iter().zip(new_of) {
            let level = was.example.level;
            if let Some(now) = now
                && level > Level::Nothing
                && new[now].example.level >= level
                && was.example.code != new[now].example.code
                && is_off.contains(&(new[now].file, new[now].example.name()))
                && noted.insert((was.file, was.example.name()))
            {
                let words = words::example_replaced(was.example.place.as_ref());
                judged[new[now].file]
                    .notes
                    .push(self.unsure(&new[now], words));
            }
            match now.map(|now| new[now]) {
                Some(now) if now.example.level < level => {
                    judged[now.file].weakened.push(self.weaker(was, &now));
                }
                None if level > Level::Nothing
                    && self.has_item(was)
                    && noted.insert((was.file, was.example.name())) =>
                {
                    let words = words::example_gone(was.example.place.as_ref());
                    let note = self.unsure(was, words);
                    judged[was.file].notes.push(Note { line: None, ..note });
                }
                _ => {}
            }
        }
    }

    fn all_examples(&self, is_now: bool) -> Vec<Found<'_>> {
        let files = self.sides.iter().enumerate();
        files
            .flat_map(|(file, sides)| {
                let side = if is_now { &sides.now } else { &sides.was };
                let examples = side.reading.examples.iter();
                examples.map(move |example| Found { file, example })
            })
            .collect()
    }

    fn unsure(&self, it: &Found, words: String) -> Note {
        Note {
            kind: NoteKind::Unsure,
            path: self.files[it.file].path.clone(),
            line: Some(it.example.line),
            words,
        }
    }

    fn weaker(&self, was: &Found, now: &Found) -> Weakened {
        let example = now.example;
        let path = &self.files[now.file].path;
        let texts = [&*was.example.text, &*example.text];
        let place = ["example", example.name()].join("\n");
        let words = if example.is_empty {
            words::example_empty(example.place.as_ref())
        } else {
            words::example(example.place.as_ref(), &example.text)
        };
        Weakened::new(WeakKind::TestSkipped, path, texts, &place)
            .at(Some(example.line))
            .saying(words)
    }

    /// Whether the code that an example was for is still in its file.
    fn has_item(&self, it: &Found) -> bool {
        let now = &self.sides[it.file].now;
        let name = it.example.name();
        let mut parts = name.split(' ').filter(|part| !part.is_empty());
        now.language.is_some()
            && parts.all(|part| {
                !part.starts_with(char::is_alphabetic)
                    || now.reading.words.contains(&text_number(part))
            })
    }
}

/// For each old example the new one: the same code for the same item, then the
/// next one of this item, if possible one that is checked alike, then the same
/// code anywhere.
fn pair(old: &[Found], new: &[Found]) -> Vec<Option<usize>> {
    let mut pairs = Pairs {
        new_of: vec![None; old.len()],
        is_taken: vec![false; new.len()],
    };
    let item = |it: &Found<'_>| (it.file, it.example.name().to_string());
    pairs.add(old, new, |it| Some((item(it), it.example.code?)));
    pairs.add(old, new, |it| Some((item(it), it.example.level)));
    pairs.add(old, new, |it| Some(item(it)));
    pairs.add(old, new, |it| Some((it.example.name(), it.example.code?)));
    pairs.add(old, new, |it| it.example.code);
    pairs.new_of
}

struct Pairs {
    new_of: Vec<Option<usize>>,
    is_taken: Vec<bool>,
}

impl Pairs {
    fn add<'a, K: Eq + Hash>(
        &mut self,
        old: &'a [Found],
        new: &'a [Found],
        key: impl Fn(&'a Found<'a>) -> Option<K>,
    ) {
        let mut free: HashMap<K, VecDeque<usize>> = HashMap::new();
        for (i, it) in new.iter().enumerate().filter(|(i, _)| !self.is_taken[*i]) {
            if let Some(key) = key(it) {
                free.entry(key).or_default().push_back(i);
            }
        }
        for (it, now) in old.iter().zip(&mut self.new_of) {
            if now.is_none() {
                let same = key(it).and_then(|key| free.get_mut(&key));
                *now = same.and_then(VecDeque::pop_front);
                if let Some(now) = now {
                    self.is_taken[*now] = true;
                }
            }
        }
    }
}
