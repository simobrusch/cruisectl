//! The arrangement as JSON.
//!
//! The text has types of its own, so that a change of ours doesn't change what
//! people have saved. [`VERSION`] grows with every change of the text.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use uuid::Uuid;

use super::tabs::MAX_NEXT_PANE;
use super::{Flow, MAX_DEPTH, MAX_PANES, Node, PaneId, ScreenId, Shows, Tab, Tabs, Weight};
use crate::domain::ItemRef;

const VERSION: u64 = 1;

/// Why a saved arrangement can't be used. The text is for the user.
#[derive(Clone, Copy, Debug, PartialEq, Eq, thiserror::Error)]
pub enum LoadError {
    #[error(
        "Your panes and tabs were saved by a newer cruisectl, so they can't be shown. Please update."
    )]
    Newer,
    #[error("Your saved panes and tabs are damaged, so cruisectl starts with a single pane.")]
    Damaged,
}

#[derive(Deserialize)]
struct Version {
    version: u64,
}

#[derive(Serialize, Deserialize)]
struct Saved {
    version: u64,
    next_pane: u64,
    current: usize,
    tabs: Vec<SavedTab>,
}

#[derive(Serialize, Deserialize)]
struct SavedTab {
    name: String,
    focused: u64,
    used: Vec<u64>,
    zoomed: bool,
    root: SavedNode,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SavedNode {
    Pane { id: u64, shows: SavedShows },
    Row(Vec<SavedChild>),
    Column(Vec<SavedChild>),
}

#[derive(Serialize, Deserialize)]
struct SavedChild {
    weight: Weight,
    node: SavedNode,
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
enum SavedShows {
    Session(Uuid),
    Shell(Uuid),
    Page(#[serde(with = "SavedPage")] ScreenId),
    Item(ItemRef),
}

#[derive(Serialize, Deserialize)]
#[serde(remote = "ScreenId", rename_all = "snake_case")]
enum SavedPage {
    Work,
    Board,
    Backlog,
    Pipelines,
    Agents,
    Queue,
    Log,
}

impl Tabs {
    /// # Panics
    ///
    /// Never: everything in it can be written as JSON.
    pub fn to_json(&self) -> String {
        let tabs = self.list.iter().map(|tab| self.saved_tab(tab)).collect();
        let saved = Saved {
            version: VERSION,
            next_pane: self.next_pane,
            current: self.current,
            tabs,
        };
        serde_json::to_string(&saved).expect("can be written as JSON")
    }

    /// Reads a saved arrangement. If that fails, there is a single pane with the
    /// start page, and an error to show.
    pub fn from_json(text: &str) -> (Self, Option<LoadError>) {
        match load(text) {
            Ok(tabs) => (tabs, None),
            Err(error) => (Self::default(), Some(error)),
        }
    }

    fn saved_tab(&self, tab: &Tab) -> SavedTab {
        SavedTab {
            name: tab.name.clone(),
            focused: tab.focused.0,
            used: tab.used.iter().map(|pane| pane.0).collect(),
            zoomed: tab.zoomed,
            root: self.saved_node(&tab.root),
        }
    }

    fn saved_node(&self, node: &Node) -> SavedNode {
        match node {
            Node::Pane(pane) => SavedNode::Pane {
                id: pane.0,
                shows: SavedShows::from(self.shows[pane].clone()),
            },
            Node::Split {
                direction,
                children,
            } => {
                let children = children.iter().map(|(weight, node)| SavedChild {
                    weight: *weight,
                    node: self.saved_node(node),
                });
                match direction {
                    Flow::Row => SavedNode::Row(children.collect()),
                    Flow::Column => SavedNode::Column(children.collect()),
                }
            }
        }
    }
}

impl From<Shows> for SavedShows {
    fn from(shows: Shows) -> Self {
        match shows {
            Shows::Session(id) => Self::Session(id),
            Shows::Shell(id) => Self::Shell(id),
            Shows::Page(page) => Self::Page(page),
            Shows::Item(item) => Self::Item(item),
        }
    }
}

impl From<SavedShows> for Shows {
    fn from(shows: SavedShows) -> Self {
        match shows {
            SavedShows::Session(id) => Self::Session(id),
            SavedShows::Shell(id) => Self::Shell(id),
            SavedShows::Page(page) => Self::Page(page),
            SavedShows::Item(item) => Self::Item(item),
        }
    }
}

fn load(text: &str) -> Result<Tabs, LoadError> {
    // On its own, because a newer version can look different in all the rest.
    let Version { version } = serde_json::from_str(text).map_err(|_| LoadError::Damaged)?;
    if version > VERSION {
        return Err(LoadError::Newer);
    }
    let saved: Saved = serde_json::from_str(text).map_err(|_| LoadError::Damaged)?;
    checked(saved).ok_or(LoadError::Damaged)
}

/// `None` if one of the rules of an arrangement is broken.
fn checked(saved: Saved) -> Option<Tabs> {
    let mut shows = BTreeMap::new();
    let tabs = saved.tabs.into_iter();
    let list = tabs.map(|tab| checked_tab(tab, &mut shows));
    let list = list.collect::<Option<Vec<_>>>()?;
    let numbers_fit = saved.next_pane <= MAX_NEXT_PANE
        && shows.keys().all(|pane: &PaneId| pane.0 < saved.next_pane);
    let is_good = saved.version == VERSION
        && saved.current < list.len()
        && shows.len() <= MAX_PANES
        && numbers_fit;
    is_good.then_some(Tabs {
        list,
        current: saved.current,
        shows,
        next_pane: saved.next_pane,
    })
}

fn checked_tab(saved: SavedTab, shows: &mut BTreeMap<PaneId, Shows>) -> Option<Tab> {
    let root = checked_node(saved.root, None, 0, shows)?;
    let panes = root.panes();
    let focused = PaneId(saved.focused);
    let used: Vec<_> = saved.used.into_iter().map(PaneId).collect();
    let known = panes
        .iter()
        .filter(|pane| **pane != focused && used.contains(pane));
    let is_good = panes.contains(&focused)
        // So nobody is in it twice, and nobody else.
        && known.count() == used.len()
        && (!saved.zoomed || panes.len() > 1);
    is_good.then_some(Tab {
        name: saved.name,
        root,
        focused,
        used,
        zoomed: saved.zoomed,
    })
}

/// `around` is the flow of the split that holds this node, and `depth` the
/// number of splits around it.
fn checked_node(
    saved: SavedNode,
    around: Option<Flow>,
    depth: usize,
    shows: &mut BTreeMap<PaneId, Shows>,
) -> Option<Node> {
    let (direction, children) = match saved {
        SavedNode::Pane { id, shows: what } => {
            let is_new = shows.insert(PaneId(id), what.into()).is_none();
            return is_new.then_some(Node::Pane(PaneId(id)));
        }
        SavedNode::Row(children) => (Flow::Row, children),
        SavedNode::Column(children) => (Flow::Column, children),
    };
    let is_good = children.len() > 1
        && depth < MAX_DEPTH
        && around != Some(direction)
        && children.iter().all(|child| child.weight > 0);
    let children = is_good.then_some(children)?.into_iter().map(|child| {
        let node = checked_node(child.node, Some(direction), depth + 1, shows)?;
        Some((child.weight, node))
    });
    let children = children.collect::<Option<Vec<_>>>()?;
    Some(Node::Split {
        direction,
        children,
    })
}
