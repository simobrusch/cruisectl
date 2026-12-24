//! Answers that GitHub can call unchanged. Such an answer costs nothing.

use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use reqwest::Url;
use reqwest::header::HeaderValue;

/// In bytes, as GitHub sent them. The oldest answers go first.
const MOST: usize = 16 * 1024 * 1024;

/// The same address can be read as different types.
type Name = (String, TypeId);

struct Kept {
    etag: HeaderValue,
    answer: Arc<dyn Any + Send + Sync>,
    size: usize,
    used: u64,
}

#[derive(Default)]
struct Shelf {
    kept: HashMap<Name, Kept>,
    size: usize,
    uses: u64,
}

/// What a client has read. A restart begins with nothing.
#[derive(Default)]
pub(super) struct Memory(Mutex<Shelf>);

impl Memory {
    /// The last answer from this address, with its mark.
    pub fn find<T: Send + Sync + 'static>(&self, url: &Url) -> Option<(HeaderValue, Arc<T>)> {
        let mut shelf = self.shelf();
        shelf.uses += 1;
        let uses = shelf.uses;
        let kept = shelf.kept.get_mut(&name::<T>(url))?;
        kept.used = uses;
        let answer = kept.answer.clone().downcast().ok()?;
        Some((kept.etag.clone(), answer))
    }

    pub fn keep<T: Send + Sync + 'static>(
        &self,
        url: &Url,
        etag: HeaderValue,
        answer: Arc<T>,
        size: usize,
    ) {
        let mut shelf = self.shelf();
        let name = name::<T>(url);
        shelf.remove(&name);
        if size > MOST {
            return;
        }
        while shelf.size + size > MOST {
            let oldest = shelf.kept.iter().min_by_key(|(_, kept)| kept.used);
            let Some(oldest) = oldest.map(|(name, _)| name.clone()) else {
                break;
            };
            shelf.remove(&oldest);
        }
        shelf.uses += 1;
        shelf.size += size;
        let used = shelf.uses;
        let kept = Kept {
            etag,
            answer,
            size,
            used,
        };
        shelf.kept.insert(name, kept);
    }

    fn shelf(&self) -> MutexGuard<'_, Shelf> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl Shelf {
    fn remove(&mut self, name: &Name) {
        if let Some(kept) = self.kept.remove(name) {
            self.size -= kept.size;
        }
    }
}

fn name<T: 'static>(url: &Url) -> Name {
    (url.to_string(), TypeId::of::<T>())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_answer_that_was_not_used_for_longest_goes_first() {
        let memory = Memory::default();
        let url = |name: &str| -> Url {
            let url = format!("https://api.example.com/{name}");
            url.parse().expect("an address")
        };
        let keep = |name: &str, size: usize| {
            let etag = HeaderValue::from_static("x");
            memory.keep(&url(name), etag, Arc::new(name.to_string()), size);
        };
        let has = |name: &str| memory.find::<String>(&url(name)).is_some();
        keep("a", MOST / 2);
        keep("b", MOST / 2);
        assert!(has("a"));

        keep("c", MOST / 2);
        assert_eq!(["a", "b", "c"].map(has), [true, false, true]);
        // It takes the place of its older self.
        keep("a", MOST / 2);
        assert_eq!(["a", "c"].map(has), [true, true]);

        // It would push out all others and still not fit.
        keep("d", MOST + 1);
        assert_eq!(["a", "c", "d"].map(has), [true, true, false]);
        assert!(memory.find::<u32>(&url("a")).is_none());
    }
}
