//! The links of the base branch. A file behind one has more names than its own, and a
//! command may use any of them.

use std::collections::{HashMap, HashSet, VecDeque};

/// As many as Linux follows for one path.
const MAX_FOLLOWED: usize = 40;
/// A file with more names than that is taken for one that matters.
const MAX_NAMES: usize = 1000;

/// Where a link leads to in the end.
#[derive(Debug, PartialEq, Eq)]
enum End {
    /// A path in the repo, which may not exist. `""` is the root.
    Inside(String),
    Outside,
    /// It leads back to itself.
    Nowhere,
}

#[derive(Default)]
pub(super) struct Links {
    ends: HashMap<String, End>,
    /// The links that lead to each path.
    to: HashMap<String, Vec<String>>,
}

impl Links {
    /// Each link with the path that it leads to, as it is written.
    pub(super) fn new(links: &[(String, String)]) -> Self {
        let written: HashMap<&str, &str> = links
            .iter()
            .map(|(path, to)| (path.as_str(), to.as_str()))
            .collect();
        let mut all = Self::default();
        for (path, _) in links {
            let end = follow(path, &written);
            if let End::Inside(to) = &end {
                all.to.entry(to.clone()).or_default().push(path.clone());
            }
            all.ends.insert(path.clone(), end);
        }
        all
    }

    /// All names of a file, first its own. `None` if there are too many.
    pub(super) fn names(&self, path: &str) -> Option<Vec<String>> {
        let mut names = vec![path.to_string()];
        if self.to.is_empty() {
            return Some(names);
        }
        // Each one with the links that it goes through.
        let mut through: Vec<Vec<&str>> = vec![Vec::new()];
        let mut at = 0;
        while let Some(name) = names.get(at).cloned() {
            let folders = name.match_indices('/').map(|(end, _)| end);
            for end in [0].into_iter().chain(folders).chain([name.len()]) {
                let (folder, rest) = name.split_at(end);
                let rest = rest.trim_start_matches('/');
                for link in self.to.get(folder).into_iter().flatten() {
                    // One that leads to a folder above itself has no end.
                    let is_circle = !through[at].is_empty() && is_below(link, folder);
                    if is_circle || through[at].contains(&link.as_str()) {
                        continue;
                    }
                    let other = [link, rest].join("/");
                    let other = other.trim_end_matches('/').to_string();
                    if !names.contains(&other) {
                        names.push(other);
                        through.push([&through[at][..], &[link.as_str()]].concat());
                    }
                }
            }
            if names.len() > MAX_NAMES {
                return None;
            }
            at += 1;
        }
        Some(names)
    }

    /// The links without a text of their own in the repo: those to a folder and those
    /// to nothing.
    pub(super) fn without_text(&self, paths: &[String]) -> HashSet<String> {
        if self.ends.is_empty() {
            return HashSet::new();
        }
        let files: HashSet<&str> = paths.iter().map(String::as_str).collect();
        let is_empty = |end: &End| match end {
            End::Inside(to) => !files.contains(to.as_str()),
            End::Outside => false,
            End::Nowhere => true,
        };
        let ends = self.ends.iter().filter(|(_, end)| is_empty(end));
        ends.map(|(path, _)| path.clone()).collect()
    }

    pub(super) fn leads_out(&self, path: &str) -> bool {
        self.ends.get(path) == Some(&End::Outside)
    }
}

fn is_below(path: &str, folder: &str) -> bool {
    let rest = path.strip_prefix(folder);
    folder.is_empty() || rest.is_some_and(|rest| rest.starts_with('/'))
}

/// As the system does it, link by link.
fn follow(path: &str, written: &HashMap<&str, &str>) -> End {
    let mut left: VecDeque<&str> = path.split('/').collect();
    let mut at: Vec<&str> = Vec::new();
    let mut followed = 0;
    while let Some(part) = left.pop_front() {
        match part {
            "" | "." => continue,
            ".." if at.pop().is_some() => continue,
            ".." => return End::Outside,
            _ => at.push(part),
        }
        let Some(to) = written.get(at.join("/").as_str()) else {
            continue;
        };
        followed += 1;
        if followed > MAX_FOLLOWED {
            return End::Nowhere;
        }
        if to.starts_with('/') {
            return End::Outside;
        }
        at.pop();
        for part in to.split('/').rev() {
            left.push_front(part);
        }
    }
    End::Inside(at.join("/"))
}
