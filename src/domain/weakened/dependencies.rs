//! Dependencies that are new or got newer. One that goes or gets older can be
//! what ran the tests.

use std::collections::{HashMap, HashSet};

use super::numbers::Numbers;
use super::tree::{Node, has};

/// Where they are in a manifest.
pub(super) const PARTS: &str = "build-dependencies dependencies dev-dependencies \
    devDependencies optionalDependencies peerDependencies";
/// How often one name is there, or how much one dependency says, at most.
const MAX_SAME: usize = 20;
/// What a dependency may say about itself. `path` or `git` could bring any code.
const OF_ONE: &str = "default-features extras features markers optional python version workspace";

/// Compares two lists, or two tables, with a name for each dependency. `known` are
/// the [`names`] of all that the file had: a second entry can win over the first.
pub(super) fn are_fine(was: Option<&Node>, now: Option<&Node>, known: &HashSet<String>) -> bool {
    let (Some(old), Some(new)) = (entries(was), entries(now)) else {
        return false;
    };
    let mut rest: HashMap<&str, Vec<&Node>> = HashMap::new();
    for (name, node) in new {
        rest.entry(name).or_default().push(node);
    }
    if rest.values().any(|nodes| nodes.len() > MAX_SAME) {
        return false;
    }
    for (name, node) in old {
        let Some(nodes) = rest.get_mut(name) else {
            return false;
        };
        let same = nodes.iter().position(|other| *other == node);
        let Some(at) = same.or_else(|| nodes.iter().position(|other| rises(node, other))) else {
            return false;
        };
        nodes.swap_remove(at);
    }
    rest.iter().all(|(name, nodes)| {
        nodes.is_empty() || !known.contains(&bare(name)) && nodes.iter().all(|node| is_plain(node))
    })
}

/// The names of the dependencies in a list or a table, as far as they have one.
pub(super) fn names(node: &Node) -> Vec<String> {
    match node {
        Node::Map(entries) => entries.iter().map(|(name, _)| bare(name)).collect(),
        Node::List(nodes) => {
            let names = nodes.iter().filter_map(|node| Some(entry(node)?.0));
            names.map(bare).collect()
        }
        Node::Text(_) | Node::Plain(_) => Vec::new(),
    }
}

/// Without the place behind it, and in the one way that Python writes it.
fn bare(name: &str) -> String {
    let name = name.split(' ').next().unwrap_or_default();
    name.to_ascii_lowercase().replace(['_', '.'], "-")
}

/// An entry such as `pytest>=8`, with its name.
fn entry(node: &Node) -> Option<(&str, &Node)> {
    let text = node.text()?;
    let end = text.find(|c: char| " <>=!~^;[(@".contains(c));
    Some((&text[..end.unwrap_or(text.len())], node))
}

fn entries(node: Option<&Node>) -> Option<Vec<(&str, &Node)>> {
    match node {
        None => Some(Vec::new()),
        Some(Node::Map(entries)) => {
            let entries = entries.iter().map(|(name, node)| (name.as_str(), node));
            Some(entries.collect())
        }
        Some(Node::List(nodes)) => nodes.iter().map(entry).collect(),
        Some(Node::Text(_) | Node::Plain(_)) => None,
    }
}

/// Only names and versions, no address and no path.
fn is_plain(node: &Node) -> bool {
    let is_version = |text: &str| {
        let known = ["workspace:", "catalog:"];
        let version = known.iter().find_map(|start| text.strip_prefix(start));
        !version.unwrap_or(text).contains([':', '/', '@'])
    };
    match node {
        Node::Text(text) | Node::Plain(text) => is_version(text),
        Node::List(nodes) => nodes.iter().all(|node| node.text().is_some_and(is_version)),
        Node::Map(entries) => entries
            .iter()
            .all(|(key, node)| has(OF_ONE, key) && !matches!(node, Node::Map(_)) && is_plain(node)),
    }
}

/// Whether nothing but the version differs, and rose.
fn rises(was: &Node, now: &Node) -> bool {
    match (was, now) {
        (Node::Text(old) | Node::Plain(old), Node::Text(new) | Node::Plain(new)) => {
            is_plain(now)
                && Numbers::between(old, new).is_some_and(|numbers| {
                    let before = numbers.before;
                    let is_name = before.contains(char::is_alphabetic)
                        && !before.contains(['<', '>', '=', '~', '^']);
                    !is_name && !before.contains(';') && numbers.is_newer()
                })
        }
        (Node::Map(old), Node::Map(new)) => {
            old.len() == new.len()
                && old.len() <= MAX_SAME
                && old.iter().all(|(key, old)| {
                    let new = new.iter().find(|(other, _)| other == key);
                    new.is_some_and(|(_, new)| old == new || key == "version" && rises(old, new))
                })
        }
        _ => false,
    }
}
