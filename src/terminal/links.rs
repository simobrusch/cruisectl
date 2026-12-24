//! The addresses of the links on a screen.
//!
//! The emulator keeps a copy per link that a program opens, which can be one
//! per cell. So it only gets a number, and the addresses are here.

use std::collections::{BTreeSet, HashMap, VecDeque};
use std::sync::Arc;

use serde::{Deserialize, Serialize};

use super::rows::Row;

/// For all addresses together. Cells with a link that had to go stay as text.
/// One message to the UI may hold all of them.
const MAX_BYTES: usize = 512 * 1024;
/// Roughly what an address takes besides its text.
const ENTRY: usize = 100;

/// The addresses behind the numbers in [`Run::link`](super::Run::link). A
/// number always means the same address as long as the program runs.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Addresses(Vec<(u32, String)>);

impl Addresses {
    pub fn get(&self, number: u32) -> Option<&str> {
        let index = self.0.binary_search_by_key(&number, |(number, _)| *number);
        Some(&self.0[index.ok()?].1)
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    /// Without those that are the same in `old`.
    pub(super) fn missing_in(&self, old: &Self) -> Self {
        let is_new = |(number, address): &&(u32, String)| old.get(*number) != Some(address);
        Self(self.0.iter().filter(is_new).cloned().collect())
    }

    /// Takes the new ones and keeps only what the rows need.
    pub(super) fn update<'a>(&mut self, new: Self, rows: impl IntoIterator<Item = &'a Row>) {
        self.0.retain(|(number, _)| new.get(*number).is_none());
        self.0.extend(new.0);
        let used = used(rows);
        self.0.retain(|(number, _)| used.contains(number));
        self.0.sort_unstable_by_key(|(number, _)| *number);
    }
}

fn used<'a>(rows: impl IntoIterator<Item = &'a Row>) -> BTreeSet<u32> {
    let runs = rows.into_iter().flat_map(|row| &row.runs);
    runs.filter_map(|run| run.link).collect()
}

#[derive(Debug, Default)]
pub(super) struct Links {
    addresses: VecDeque<Arc<str>>,
    numbers: HashMap<Arc<str>, u32>,
    /// The number of the oldest address.
    first: u32,
    bytes: usize,
}

impl Links {
    /// `None` when all numbers are used up, which takes billions of links.
    pub(super) fn number(&mut self, address: &str) -> Option<u32> {
        if let Some(number) = self.numbers.get(address) {
            return Some(*number);
        }
        let known = u32::try_from(self.addresses.len()).ok()?;
        let number = self.first.checked_add(known)?;
        let address: Arc<str> = address.into();
        self.bytes += address.len() + ENTRY;
        self.addresses.push_back(Arc::clone(&address));
        self.numbers.insert(address, number);
        while self.bytes > MAX_BYTES {
            self.forget_oldest();
        }
        Some(number)
    }

    /// Never uses a number again, since the UI may still have the old ones.
    pub(super) fn forget_all(&mut self) {
        while !self.addresses.is_empty() {
            self.forget_oldest();
        }
    }

    pub(super) fn of(&self, rows: &[Row]) -> Addresses {
        let known = |number| Some((number, self.address(number)?.to_owned()));
        Addresses(used(rows).into_iter().filter_map(known).collect())
    }

    pub(super) fn address(&self, number: u32) -> Option<&str> {
        let index = usize::try_from(number.checked_sub(self.first)?).ok()?;
        self.addresses.get(index).map(AsRef::as_ref)
    }

    fn forget_oldest(&mut self) {
        if let Some(oldest) = self.addresses.pop_front() {
            self.numbers.remove(&oldest);
            self.bytes -= oldest.len() + ENTRY;
            self.first += 1;
        }
    }
}

#[cfg(test)]
mod tests;
