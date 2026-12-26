//! What matters about the pull requests and agents of a card.

use std::collections::HashMap;

use jiff::Timestamp;
use ratatui::style::Style;

use crate::domain::{
    Cleanliness, Flaw, ItemRef, Pr, Review, RunIndex, SessionState, Snapshot, Story, StoryKey,
    Verdict, WorkItem,
};
use crate::ui::screens::View;
use crate::ui::screens::words::age;
use crate::ui::text::clean;
use crate::ui::theme::Theme;
use crate::ui::unsaved::{edit_mark, is_unsaved};

const CHECKS_FAILED: &str = "checks failed";
const PUTTING_BACK: &str = "being put back";

/// A short text on a card.
#[derive(Clone)]
pub(super) struct Fact {
    pub text: String,
    /// What says enough where the whole text would need several lines.
    pub narrow: Option<String>,
    pub style: Style,
    /// Such a fact is always shown.
    pub needs_attention: bool,
}

pub(super) struct Facts<'a> {
    /// The open pull requests of each story.
    prs: HashMap<&'a StoryKey, Vec<&'a Pr>>,
    snapshot: &'a Snapshot,
    needs_you: &'a [WorkItem],
    runs: RunIndex<'a>,
    now: Timestamp,
    /// Whoever waits since before this has waited too long.
    too_long_ago: Timestamp,
}

impl<'a> Facts<'a> {
    pub fn new(view: &View<'a>) -> Self {
        let snapshot = view.snapshot;
        let mut prs: HashMap<_, Vec<_>> = HashMap::new();
        for pr in snapshot.prs.iter().filter(|pr| pr.is_open()) {
            if let Some(key) = &pr.story {
                prs.entry(key).or_default().push(pr);
            }
        }
        Self {
            prs,
            snapshot,
            needs_you: &view.work.needs_you,
            now: view.now,
            too_long_ago: view.too_long_ago(),
            runs: RunIndex::new(snapshot),
        }
    }

    /// The numbers of the open pull requests, such as `#88`.
    pub fn numbers(&self, story: &Story) -> Option<String> {
        let numbers: Vec<String> = self
            .open_prs(&story.key)
            .map(|pr| format!("#{}", pr.id.number))
            .collect();
        Some(numbers.join(" ")).filter(|text| !text.is_empty())
    }

    /// The status, then the most important first.
    pub fn about(&self, story: &Story, theme: Theme) -> Vec<Fact> {
        let key = &story.key;
        let fact = |text: String, style, needs_attention| Fact {
            text: clean(&text),
            narrow: None,
            style,
            needs_attention,
        };
        let reasons = self.reasons(key);
        // With a reason to act, it is not the others who are waited for.
        let waiting = self.waiting_for(key).filter(|_| reasons.is_empty());
        let answer = self.answer(key).map(|clean| (clean.short(), clean));
        let is_said = |text: &str| {
            let answer = answer.as_ref().map(|(answer, _)| answer.as_str());
            answer.is_some_and(|answer| answer.ends_with(&format!(": {text}")))
        };
        let late = self
            .waits_since(key)
            .filter(|since| *since < self.too_long_ago);
        let late = late.map(|since| format!("waits too long: {}", age(self.now, since)));
        let failed = self.checks_failed(key) && !is_said(CHECKS_FAILED);
        let failed = failed.then(|| CHECKS_FAILED.into());
        let status = self.status(story).map(String::from);
        let status = status.map(|text| fact(text, theme.dim(), true));
        let reasons = reasons.into_iter().filter(|text| !is_said(text));
        let reasons = reasons.map(|text| fact(text, theme.warning(), true));
        let half_undone = self.snapshot.putting_back.contains(key);
        let half_undone = half_undone.then(|| fact(PUTTING_BACK.into(), theme.active(), true));
        let edit = edit_mark(story, self.snapshot);
        let edit = edit.map(|text| fact(text.into(), theme.warning(), true));
        let answer = answer.as_ref().map(|(text, clean)| {
            let style = match clean {
                Cleanliness::Clean(_) => theme.good(),
                Cleanliness::NotClean { .. } => theme.danger(),
                Cleanliness::Unknown(_) => theme.dim(),
            };
            // What is wrong matters more than that something is.
            let narrow = match clean {
                Cleanliness::NotClean { flaws, .. } => flaws.first().map(Flaw::short),
                Cleanliness::Unknown(_) => Some("not proven"),
                Cleanliness::Clean(_) => None,
            };
            Fact {
                narrow: narrow.map(String::from),
                ..fact(text.clone(), style, true)
            }
        });
        status
            .into_iter()
            .chain(edit)
            .chain(half_undone)
            .chain(reasons)
            .chain(late.map(|text| fact(text, theme.warning(), true)))
            .chain(answer)
            .chain(failed.map(|text| fact(text, theme.danger(), true)))
            .chain(
                self.working_agent(key)
                    .map(|text| fact(text, theme.active(), false)),
            )
            .chain(waiting.map(|text| fact(text, theme.dim(), false)))
            .collect()
    }

    /// The name of the status, if the column does not already say it.
    fn status(&self, story: &'a Story) -> Option<&'a str> {
        let column = self.snapshot.column_of(story);
        let column = column.and_then(|index| self.snapshot.columns.get(index));
        let is_clear = column.is_some_and(|column| column.statuses.len() < 2);
        (!is_clear || is_unsaved(&story.key)).then_some(story.status.name.as_str())
    }

    fn open_prs(&self, key: &StoryKey) -> impl Iterator<Item = &'a Pr> {
        self.prs.get(key).into_iter().flatten().copied()
    }

    /// Why the story, its pull requests or their runs need me, in the words of
    /// My work and each only once.
    fn reasons(&self, key: &StoryKey) -> Vec<String> {
        let is_about = |item: &ItemRef| match item {
            ItemRef::Story(other) => other == key,
            ItemRef::Pr(id) => self.open_prs(key).any(|pr| pr.id == *id),
            // Its story isn't on the board.
            ItemRef::Work(_) => false,
            ItemRef::Run(id) => self
                .open_prs(key)
                .any(|pr| self.runs.runs_of(pr).any(|run| run.id == *id)),
        };
        let mut reasons: Vec<String> = Vec::new();
        for work in self.needs_you.iter().filter(|work| is_about(&work.item)) {
            if !reasons.contains(&work.reason) {
                reasons.push(work.reason.clone());
            }
        }
        reasons
    }

    /// The agent, if the newest session of the story is at work.
    fn working_agent(&self, key: &StoryKey) -> Option<String> {
        let sessions = self.snapshot.sessions.iter();
        let newest = sessions
            .filter(|x| x.story == *key && self.snapshot.is_of_site(x))
            .max_by_key(|session| session.since)?;
        match newest.state {
            SessionState::Working => Some(format!("{} works", newest.agent)),
            SessionState::Running { .. } => Some(format!("{} runs", newest.agent)),
            _ => None,
        }
    }

    fn waiting_for(&self, key: &StoryKey) -> Option<String> {
        let reviews = self.open_prs(key).flat_map(|pr| &pr.reviewers);
        let mut asked: Vec<&Review> = Vec::new();
        for review in reviews.filter(|review| review.verdict == Verdict::Waiting) {
            if asked
                .iter()
                .all(|other| other.person.id != review.person.id)
            {
                asked.push(review);
            }
        }
        let names: Vec<String> = asked.iter().map(|review| review.name()).collect();
        (!names.is_empty()).then(|| format!("waiting for {}", names.join(", ")))
    }

    /// Since when somebody could have reviewed or answered.
    fn waits_since(&self, key: &StoryKey) -> Option<Timestamp> {
        self.open_prs(key).flat_map(Pr::waits).min()
    }

    /// Whether the story is clean, which is only as good as its worst open pull
    /// request. The most important reason counts among equal ones.
    fn answer(&self, key: &StoryKey) -> Option<&'a Cleanliness> {
        let rank = |clean: &Cleanliness| match clean {
            Cleanliness::NotClean { flaws, gaps } => {
                (0, flaws.first().cloned(), gaps.first().cloned())
            }
            Cleanliness::Unknown(gaps) => (1, None, gaps.first().cloned()),
            Cleanliness::Clean(_) => (2, None, None),
        };
        self.open_prs(key)
            .map(|pr| &pr.clean)
            .min_by_key(|clean| rank(clean))
    }

    fn checks_failed(&self, key: &StoryKey) -> bool {
        self.open_prs(key).any(|pr| self.runs.has_failed_checks(pr))
    }
}
