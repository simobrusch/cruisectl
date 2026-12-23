//! Which task of the original a written task is, so that it keeps its id.

use std::collections::{HashMap, HashSet, VecDeque};

use uuid::Uuid;

use super::align::{align, between};
use super::outline::Task;
use super::tree::{Block, Inline};

/// Tasks keep their id by their text: first those in the old order, then moved
/// ones. A task with a new text is the one that stood between the same
/// neighbors. Any other task is new.
#[derive(Default)]
pub(super) struct Ids {
    /// For each task in the order in which they are written, its old self.
    tasks: VecDeque<Option<Task>>,
    used: HashSet<String>,
}

impl Ids {
    /// `old` are the tasks that the edit touched, `new` the blocks after it.
    pub fn new(old: &[Task], new: &[&Block]) -> Self {
        let mut written: Vec<&[Inline]> = Vec::new();
        for block in new {
            add_tasks(block, &mut written);
        }
        let words: Vec<&[Inline]> = old.iter().map(|task| task.words.as_slice()).collect();
        let in_order = align(&words, &written);
        let mut found = in_order.clone();
        let mut left = vec![true; old.len()];
        for at in found.iter().flatten() {
            left[*at] = false;
        }
        let mut moved: HashMap<&[Inline], VecDeque<usize>> = HashMap::new();
        for at in (0..old.len()).filter(|at| left[*at]) {
            moved.entry(words[at]).or_default().push_back(at);
        }
        for (at, words) in written.iter().enumerate() {
            if found[at].is_none() {
                found[at] = moved.get_mut(words).and_then(VecDeque::pop_front);
                if let Some(old) = found[at] {
                    left[old] = false;
                }
            }
        }
        let open: Vec<bool> = found.iter().map(Option::is_none).collect();
        let reworded = between(&in_order, &left, &open);
        let found = found.into_iter().zip(reworded);
        let tasks = found.map(|(same, reworded)| Some(old[same.or(reworded)?].clone()));
        Self {
            tasks: tasks.collect(),
            used: HashSet::new(),
        }
    }

    /// The id of the next task and of the list that it was in.
    pub fn next(&mut self) -> (String, String) {
        match self.tasks.pop_front().flatten() {
            Some(task) => (self.once(task.id), task.list_id),
            None => (self.once(String::new()), String::new()),
        }
    }

    /// The id, or a new one if it is empty or already taken.
    pub fn once(&mut self, id: String) -> String {
        let free = !id.is_empty() && !self.used.contains(&id);
        let id = if free { id } else { Uuid::new_v4().to_string() };
        self.used.insert(id.clone());
        id
    }
}

/// The texts of all tasks, in the order in which they are written.
fn add_tasks<'a>(block: &'a Block, found: &mut Vec<&'a [Inline]>) {
    match block {
        Block::Quote(blocks) => blocks.iter().for_each(|block| add_tasks(block, found)),
        Block::List { items, .. } => {
            for item in items {
                if item.task.is_some() {
                    found.push(item.words());
                }
                item.blocks.iter().for_each(|block| add_tasks(block, found));
            }
        }
        _ => {}
    }
}
