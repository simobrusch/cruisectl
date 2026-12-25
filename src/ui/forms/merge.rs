//! Merges a pull request the way that its repo allows.

use crossterm::event::{KeyCode, KeyEvent};
use ratatui::Frame;
use ratatui::layout::Rect;

use super::fields::{EDIT, Fields, SEND, one_row, short};
use super::start::page::{Page, draw_long_trouble, hint};
use super::{After, Form, FormStep, Opened};
use crate::domain::{
    Cleanliness, Content, Deed, MergeMethod, MergePlan, MergeState, MergeWay, Pr, PrId, Sha,
    Snapshot, StoryKey, Subject, is_done,
};
use crate::ui::app::hints::Hint;
use crate::ui::hits::Target;
use crate::ui::screens::View;
use crate::ui::text::clean;

const HOW: &str = "How";
const TITLE: &str = "Title";
const TEXT: &str = "Text";
/// So many reasons leave room for the rest. The question before the merge has all of them.
const MOST_REASONS: usize = 3;
/// If it can't be merged, there is nothing else to show.
const MORE_REASONS: usize = 8;
const NEW_COMMITS: &str = "New commits came since you looked. Close this and look at them first.";
const STACK: &str = "A merge would take other pull requests along, because this one is part of a \
    stack. Merge it in the browser.";
const NO_WAY: &str = "The rules of this repo allow no way of merging. Ask an administrator.";
const BLOCKED: &str = "GitHub doesn't let this be merged yet. The reasons are above.";
const NOT_READ: &str = "Wait until GitHub has answered.";
const NO_TITLE: &str = "Write a title first.";

/// `seen` is the commit that the user has in front of them.
pub fn open(id: &PrId, seen: Option<&Sha>, s: &Snapshot) -> Result<Opened, String> {
    let pr = s.prs.iter().find(|pr| pr.id == *id);
    let pr = pr.ok_or("This pull request isn't in the list any more.")?;
    if pr.is_merged() {
        return Err("This is merged already.".into());
    }
    if !pr.is_open() {
        return Err("This is closed. Open it again on GitHub first.".into());
    }
    let form = MergeForm::new(pr, seen.unwrap_or(&pr.head), after(pr, s));
    Ok(Opened::Form(Box::new(form)))
}

/// What can follow the merge.
fn after(pr: &Pr, s: &Snapshot) -> (Option<String>, Option<StoryKey>) {
    let repo = s.repos.iter().find(|repo| repo.id == pr.id.repo);
    // The branch of a fork is in another repo, whose name stands in front.
    let is_ours = !pr.branch.contains(':');
    let default = repo.and_then(|repo| repo.default_branch.as_ref());
    let may_go = is_ours && default.is_some_and(|default| *default != pr.branch);
    let story = pr.story.as_ref();
    let story = story.and_then(|key| s.stories.iter().find(|story| story.key == *key));
    // Its work goes on as long as another one is open.
    let is_other = |other: &Pr| other.id != pr.id && other.is_open() && other.story == pr.story;
    let story = story.filter(|story| !is_done(s, story) && !s.prs.iter().any(is_other));
    (
        may_go.then(|| pr.branch.clone()),
        story.map(|story| story.key.clone()),
    )
}

#[derive(Debug)]
struct MergeForm {
    pr: PrId,
    name: String,
    /// The user decides about this commit, and about no other.
    head: Sha,
    branch: Option<String>,
    story: Option<StoryKey>,
    /// `None` until GitHub has answered.
    plan: Option<MergePlan>,
    /// The ways with the texts as the user left them.
    ways: Vec<MergeWay>,
    /// Which of them stands in the fields.
    shown: usize,
    fields: Fields,
    /// What was typed before, until the ways are there.
    kept: Option<MergeWay>,
    problem: Option<&'static str>,
}

impl MergeForm {
    fn new(pr: &Pr, head: &Sha, (branch, story): (Option<String>, Option<StoryKey>)) -> Self {
        Self {
            pr: pr.id.clone(),
            name: one_row(&pr.title, 60),
            head: head.clone(),
            branch,
            story,
            plan: None,
            ways: Vec::new(),
            shown: 0,
            fields: Fields::default(),
            kept: None,
            problem: None,
        }
    }

    fn look(&self) -> Subject {
        Subject::MergePlan(self.pr.clone())
    }

    /// Why this can't be merged from here, whatever the user fills in.
    fn refusal(&self) -> Option<&'static str> {
        let plan = self.plan.as_ref()?;
        if plan.head != self.head {
            Some(NEW_COMMITS)
        } else if plan.is_stacked {
            Some(STACK)
        } else if matches!(plan.merge, MergeState::Blocked { .. }) {
            Some(BLOCKED)
        } else if !plan.has_queue && self.ways.is_empty() {
            Some(NO_WAY)
        } else {
            None
        }
    }

    fn has_queue(&self) -> bool {
        self.plan.as_ref().is_some_and(|plan| plan.has_queue)
    }

    /// The way with what stands in the fields.
    fn way(&self) -> Option<MergeWay> {
        let way = self.ways.get(self.shown)?;
        Some(match way.method {
            MergeMethod::Rebase => way.clone(),
            method => MergeWay {
                method,
                title: self.fields.text(TITLE).into(),
                body: self.fields.text(TEXT).into(),
            },
        })
    }

    fn deed(&self) -> Option<Deed> {
        let plan = self.plan.as_ref()?;
        let way = self.way().filter(|_| !plan.has_queue);
        if way.is_none() && !plan.has_queue {
            return None;
        }
        let (title, body) = way
            .as_ref()
            .map(|way| (way.title.trim().into(), way.body.trim().into()))
            .unwrap_or_default();
        Some(Deed::Merge {
            pr: self.pr.clone(),
            head: self.head.clone(),
            method: way.map(|way| way.method),
            title,
            body,
        })
    }

    fn send(&mut self) -> FormStep {
        self.problem = self.refusal();
        let Some(deed) = self.deed().filter(|_| self.problem.is_none()) else {
            self.problem = self.problem.or(Some(NOT_READ));
            return FormStep::Stay;
        };
        // GitHub would take one of its own then, which nobody has seen.
        let needs_title = |deed: &Deed| {
            let Deed::Merge { method, title, .. } = deed else {
                return false;
            };
            let has_commit = matches!(method, Some(MergeMethod::Merge | MergeMethod::Squash));
            has_commit && title.is_empty()
        };
        if needs_title(&deed) {
            self.problem = Some(NO_TITLE);
            return FormStep::Stay;
        }
        FormStep::Send(Box::new(deed.into()))
    }

    /// Puts another way into the fields, if the user chose one.
    fn turn(&mut self) {
        let chosen = self.fields.chosen(HOW).unwrap_or(self.shown);
        if chosen == self.shown {
            return;
        }
        if let Some(way) = self.way() {
            self.ways[self.shown] = way;
        }
        self.show(chosen);
    }

    fn show(&mut self, place: usize) {
        self.shown = place;
        let Some(way) = self.ways.get(place).filter(|_| !self.has_queue()) else {
            self.fields = Fields::default();
            return;
        };
        let names = self.ways.iter().map(|way| name_of(way.method)).collect();
        let fields = Fields::default().choice(HOW, names, place);
        self.fields = match way.method {
            MergeMethod::Rebase => fields,
            MergeMethod::Merge | MergeMethod::Squash => {
                fields.line(TITLE, &way.title).long(TEXT, &way.body)
            }
        };
    }

    fn about(&self) -> Vec<String> {
        let Some(plan) = &self.plan else {
            return Vec::new();
        };
        let mut about = vec![format!(
            "Commit {} into {}.",
            short(&self.head),
            clean(&plan.base)
        )];
        if plan.head != self.head {
            return about;
        }
        let mut reasons = Vec::new();
        match &plan.merge {
            MergeState::Ready => {}
            MergeState::Blocked { by, gaps } => {
                about.push("GitHub doesn't let this be merged yet:".into());
                reasons.extend(by.iter().map(ToString::to_string));
                reasons.extend(gaps.iter().map(ToString::to_string));
            }
            MergeState::Unknown(gaps) => {
                about.push("Nobody knows whether GitHub lets this be merged:".into());
                reasons.extend(gaps.iter().map(ToString::to_string));
            }
        }
        let is_blocked = matches!(plan.merge, MergeState::Blocked { .. });
        let most = if is_blocked {
            MORE_REASONS
        } else {
            MOST_REASONS
        };
        about.extend(listed(&reasons, most));
        let doubts = doubts(&plan.clean, &self.head);
        about.extend(doubts);
        if plan.has_queue && !plan.is_stacked {
            about.push(
                "The branch has a merge queue. It decides how this is merged, and when.".into(),
            );
        } else if self
            .way()
            .is_some_and(|way| way.method == MergeMethod::Rebase)
        {
            about.push("The commits keep their texts.".into());
        }
        about
    }

    fn hints(&self) -> Vec<Hint> {
        let what = if self.has_queue() {
            "Into the queue"
        } else {
            "Merge"
        };
        let can_send = self.plan.is_some() && self.refusal().is_none();
        let send = can_send.then(|| Hint::new("Ctrl+s", what, Target::Key(SEND)));
        let fields = self.fields.hints().into_iter().filter(|_| can_send);
        let close = hint("Esc", "Cancel", KeyCode::Esc);
        send.into_iter().chain(fields).chain([close]).collect()
    }
}

fn name_of(method: MergeMethod) -> &'static str {
    match method {
        MergeMethod::Merge => "Merge commit",
        MergeMethod::Squash => "One commit",
        MergeMethod::Rebase => "Rebase",
    }
}

/// Whether it is clean, with what speaks against that.
pub(super) fn doubts(clean: &Cleanliness, head: &Sha) -> Vec<String> {
    let (first, all) = match clean {
        Cleanliness::Clean(its) if its == head => return vec!["It is clean.".into()],
        Cleanliness::Clean(_) => return vec!["Nobody knows whether it is clean.".into()],
        Cleanliness::NotClean { flaws, gaps } => {
            let flaws = flaws.iter().map(ToString::to_string);
            let all = flaws.chain(gaps.iter().map(ToString::to_string));
            ("It isn't clean:", all.collect::<Vec<_>>())
        }
        Cleanliness::Unknown(gaps) => {
            let all = gaps.iter().map(ToString::to_string).collect();
            ("Nobody knows whether it is clean:", all)
        }
    };
    [first.to_string()]
        .into_iter()
        .chain(listed(&all, MOST_REASONS))
        .collect()
}

fn listed(all: &[String], most: usize) -> Vec<String> {
    let mut shown: Vec<_> = all
        .iter()
        .map(|text| format!("- {}", clean(text)))
        .collect();
    if shown.len() > most {
        let more = shown.len() - most;
        shown.truncate(most);
        shown.push(format!("- And {more} more."));
    }
    shown
}

impl Form for MergeForm {
    fn draw(&self, frame: &mut Frame, area: Rect, view: &View) {
        let page = Page {
            title: &format!("Merge {} \"{}\"", self.pr, self.name),
            about: &self.about(),
            problem: self.problem.or_else(|| self.refusal()),
            hints: &self.hints(),
        };
        let inside = page.draw(frame, area, view);
        if self.plan.is_none() {
            draw_long_trouble(frame, inside, &self.look(), view);
        } else if self.refusal().is_none() {
            self.fields.draw(frame, inside, view);
        }
    }

    fn on_key(&mut self, key: KeyEvent) -> FormStep {
        self.problem = None;
        if key.code == KeyCode::Esc {
            return FormStep::Close;
        } else if key == SEND {
            return self.send();
        } else if let Some(text) = self.fields.to_edit().filter(|_| key == EDIT) {
            return FormStep::Edit(text);
        }
        self.fields.on_key(key);
        self.turn();
        FormStep::Stay
    }

    fn on_choice(&mut self, id: &str, _: bool) -> FormStep {
        self.fields.on_choice(id);
        self.turn();
        FormStep::Stay
    }

    fn on_point(&mut self, text: &str, limit: usize, column: usize) {
        self.fields.on_point(text, limit, column);
    }

    fn on_paste(&mut self, text: &str) {
        self.fields.on_paste(text);
    }

    fn on_text(&mut self, text: String) {
        self.fields.edited(text);
    }

    fn first_look(&self) -> Option<Subject> {
        Some(self.look())
    }

    /// The texts stay as the user left them, whatever GitHub proposes later.
    fn on_look(&mut self, content: &Content) {
        let Content::MergePlan(plan) = content else {
            return;
        };
        let same = |ways: &[MergeWay]| ways.iter().map(|way| way.method).collect::<Vec<_>>();
        let is_new = self.plan.as_ref().is_none_or(|known| {
            known.has_queue != plan.has_queue || same(&known.ways) != same(&plan.ways)
        });
        let chosen = self.way().or(self.kept.take());
        self.plan = Some(plan.clone());
        if !is_new {
            return;
        }
        let known = std::mem::take(&mut self.ways);
        self.ways.clone_from(&plan.ways);
        for way in known.into_iter().chain(chosen.clone()) {
            let mut ways = self.ways.iter_mut();
            if let Some(its) = ways.find(|its| its.method == way.method) {
                *its = way;
            }
        }
        let place = chosen.and_then(|chosen| {
            let mut ways = self.ways.iter();
            ways.position(|way| way.method == chosen.method)
        });
        self.show(place.unwrap_or(0));
    }

    /// Only what the user has changed.
    fn holds(&self) -> Option<Deed> {
        let way = self.way().filter(|_| !self.has_queue())?;
        let mut proposed = self.plan.as_ref()?.ways.iter();
        let is_same = proposed.any(|its| *its == way);
        self.deed().filter(|deed| !is_same && deed.has_text())
    }

    fn on_kept(&mut self, deed: &Deed) -> bool {
        let Deed::Merge {
            pr,
            method: Some(method),
            title,
            body,
            ..
        } = deed
        else {
            return false;
        };
        let is_ours = *pr == self.pr && *method != MergeMethod::Rebase;
        if is_ours {
            self.kept = Some(MergeWay {
                method: *method,
                title: title.clone(),
                body: body.clone(),
            });
        }
        is_ours
    }

    fn after(&self) -> Vec<After> {
        let deletes = self.plan.as_ref().is_some_and(|plan| plan.deletes_branch);
        let branch = self.branch.as_ref().filter(|_| !deletes);
        let branch = branch.map(|branch| {
            After::Deed(Deed::DeleteBranch {
                pr: self.pr.clone(),
                branch: branch.clone(),
                head: self.head.clone(),
            })
        });
        let story = self.story.clone().map(After::Finish);
        branch.into_iter().chain(story).collect()
    }
}
