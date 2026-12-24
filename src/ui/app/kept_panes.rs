//! The arrangement of the last time, and what to keep for the next one.
//!
//! Only which session or story is where. Nothing is started because of it.

use std::collections::BTreeMap;

use serde::Deserialize;
use uuid::Uuid;

use super::names::Names;
use super::panes::LIST;
use super::{App, Effect};
use crate::ui::layout::{LoadError, PaneId, Shows, Tabs};

#[derive(Default)]
pub(super) struct Kept {
    /// What is kept already. `None` if nothing is to be kept.
    last: Option<(Tabs, Numbers)>,
}

/// Those that tell sessions with the same name apart.
type Numbers = BTreeMap<Uuid, usize>;

/// Beside the arrangement in the same text.
const NUMBERS: &str = "session_numbers";

#[derive(Default, Deserialize)]
struct WithNumbers {
    #[serde(default)]
    session_numbers: Numbers,
}

impl App {
    /// From now on, the arrangement comes back as [`Effect::KeepPanes`] after
    /// each change. `kept` is the last one, if there is any.
    #[must_use]
    pub fn with_kept_panes(mut self, kept: Option<&str>) -> Self {
        let (tabs, problem) = match kept.map(Tabs::from_json) {
            Some((tabs, None)) => (known(&tabs), None),
            Some((_, problem)) => (Tabs::new("", LIST), problem),
            None => (Tabs::new("", LIST), None),
        };
        if let Some(problem) = &problem {
            self.messages.fail(&problem.to_string());
        }
        let has_story = |pane: &PaneId| matches!(tabs.shows(*pane), Some(Shows::Item(_)));
        self.panes.awaited = panes(&tabs).into_iter().filter(has_story).collect();
        let numbers = kept.filter(|_| problem.is_none()).map(numbers_in);
        let numbers = numbers.unwrap_or_default();
        // The newer version wants to find its own again.
        let is_ours = problem != Some(LoadError::Newer);
        self.panes.kept.last = is_ours.then(|| (tabs.clone(), numbers.clone()));
        self.panes.tabs = tabs;
        self.names = Names::with(numbers);
        self
    }

    /// The arrangement could not be written; `why` is for the user.
    pub fn on_not_kept(&mut self, why: &str) {
        let text = format!("Could not save your panes and tabs: {why}.");
        self.messages.fail(&text);
    }

    /// The arrangement, if it has changed. A drag counts once it has ended.
    pub(super) fn keep_panes(&mut self) -> Option<Effect> {
        self.follow_story();
        let (tabs, numbers) = self.panes.kept.last.as_mut()?;
        // Before the first snapshot, nobody has a number yet.
        let current = self.snapshot.as_ref().map(|_| self.names.numbers());
        let current = current.unwrap_or_else(|| numbers.clone());
        if self.panes.drag.is_some() || (*tabs == self.panes.tabs && *numbers == current) {
            return None;
        }
        *tabs = self.panes.tabs.clone();
        *numbers = current;
        Some(Effect::KeepPanes(to_json(tabs, numbers)))
    }
}

fn to_json(tabs: &Tabs, numbers: &Numbers) -> String {
    let text = tabs.to_json();
    let Ok(mut all) = serde_json::from_str::<serde_json::Value>(&text) else {
        return text;
    };
    if !numbers.is_empty() {
        all[NUMBERS] = serde_json::json!(numbers);
    }
    all.to_string()
}

/// If they can't be read, the sessions only get new ones.
fn numbers_in(text: &str) -> Numbers {
    let read = serde_json::from_str::<WithNumbers>(text);
    read.unwrap_or_default().session_numbers
}

fn panes(tabs: &Tabs) -> Vec<PaneId> {
    let tabs = tabs.list().iter();
    tabs.flat_map(|tab| tab.root().panes()).collect()
}

/// With the list in place of screens that have no pane yet. A screen that gets
/// one has to be let through here and drawn in `split_frame`.
fn known(tabs: &Tabs) -> Tabs {
    panes(tabs)
        .into_iter()
        .fold(tabs.clone(), |tabs, pane| match tabs.shows(pane) {
            Some(Shows::Page(_)) => tabs.show(pane, LIST),
            _ => tabs,
        })
}
