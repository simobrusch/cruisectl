//! Draws the title, the tabs and the text of the open one.

use ratatui::Frame;
use ratatui::layout::Rect;
use ratatui::text::{Line, Span};

use super::doc::{Doc, GAP};
use super::reading::Reading;
use super::shorten::{LEAST, Long, fit_line, fit_with};
use super::subject::Subject;
use super::{Context, Detail, Tab, View, agent, search, words};
use crate::domain::Run;
use crate::ui::text::{clean, fit, width, wrap};
use crate::ui::theme::Theme;

/// Rows for what is wrong with the text.
const MAX_STATE: usize = 3;

impl Detail {
    /// `switch` are the keys that lead from one pull request to another.
    pub fn draw(&self, frame: &mut Frame, area: Rect, view: &View, switch: &str) {
        let Some(subject) = Subject::find(&self.item, view.snapshot) else {
            return;
        };
        let context = Context {
            width: usize::from(area.width),
            now: view.now,
            theme: view.theme,
        };
        self.drawn.set(context);
        let mut head = vec![
            title(&subject, &context),
            self.tabs(&subject, view.theme),
            Line::default(),
        ];
        head.extend(self.pinned(&subject, &context, switch));
        let height = u16::try_from(head.len()).unwrap_or(area.height);
        for (index, (line, row)) in head.into_iter().zip(area.rows()).enumerate() {
            // The names of the tabs bring their own padding, as those of the
            // screens do.
            let row = if index == 1 { with_margin(row) } else { row };
            frame.render_widget(line, row);
            let is_updating = self.reading().is_some_and(Reading::is_updating);
            if index == 1 && self.tab == Tab::Story && is_updating {
                let note = Line::styled("Updating...", view.theme.dim());
                frame.render_widget(note.right_aligned(), row);
            }
        }
        let below = Rect {
            y: area.y + height.min(area.height),
            height: area.height.saturating_sub(height),
            ..area
        };
        self.draw_text(frame, below, &self.prepared_text(&subject, &context));
    }

    /// The text, and below it the search and the place if there is a need.
    fn draw_text(&self, frame: &mut Frame, area: Rect, doc: &Doc) {
        let is_cut = doc.rows.len() > usize::from(area.height);
        let has_footer = is_cut || !self.search.is_empty();
        let text = Rect {
            height: area.height.saturating_sub(u16::from(has_footer)),
            ..area
        };
        let matches = self.prepared.matches(doc, &self.search);
        let pager = &self.pagers[self.tab.index()];
        let (top, bottom) = pager.draw(frame, with_margin(text), doc, (true, &matches));
        let Some(footer) = area.rows().next_back().filter(|_| has_footer) else {
            return;
        };
        let place = if is_cut {
            format!("{}-{bottom} of {}", top + 1, doc.rows.len())
        } else {
            String::new()
        };
        let room = usize::from(area.width).saturating_sub(width(&place) + 2);
        if !self.search.is_empty() {
            let rows = search::starts(&matches);
            let found = found(&rows, pager.index(doc));
            let name = clean(&self.search);
            let name = fit(&name, room.saturating_sub(width(&found) + 11));
            let text = format!("Search: {name}   {found}");
            frame.render_widget(Line::styled(text, doc.theme.dim()), footer);
        }
        let place = Line::styled(place, doc.theme.dim());
        frame.render_widget(place.right_aligned(), footer);
    }

    fn tabs(&self, subject: &Subject, theme: Theme) -> Line<'static> {
        let mut spans = Vec::new();
        for tab in subject.tabs() {
            let text = format!(" {} {} ", tab.index() + 1, tab.name());
            let style = if tab == self.tab {
                theme.selected()
            } else {
                theme.dim()
            };
            spans.extend([Span::styled(text, style), Span::raw(" ")]);
        }
        Line::from(spans)
    }

    /// Says that the text is still loading or old, and why.
    fn state_of_story(&self, context: &Context) -> Vec<Line<'static>> {
        let state = self
            .reading()
            .and_then(|r| r.state(context.now, context.theme));
        let Some((text, style)) = state else {
            return Vec::new();
        };
        let rows = wrap(&text, context.width).into_iter().take(MAX_STATE);
        let rows = rows.map(|row| Line::styled(row, style));
        rows.chain([Line::default()]).collect()
    }

    /// What stays above the text while it scrolls.
    fn pinned(&self, subject: &Subject, context: &Context, switch: &str) -> Vec<Line<'static>> {
        if self.tab == Tab::Story {
            return self.state_of_story(context);
        }
        if self.tab == Tab::Agent {
            let newest = subject.newest_session();
            return newest.map_or(Vec::new(), |newest| agent::pinned(newest, context));
        }
        // Without a story the pull request is in the title already.
        let shown = self.shown_pr(subject);
        let shown = shown.filter(|_| self.tab.is_for_pr() && subject.story.is_some());
        let Some((index, pr)) = shown else {
            return Vec::new();
        };
        let place = match subject.prs.len() {
            1 => String::new(),
            all if switch.is_empty() => format!("{GAP}{} of {all}", index + 1),
            all => format!("{GAP}{} of {all}, {switch} to switch", index + 1),
        };
        let state = format!("   {}{place}", words::pr_state(pr));
        let title = format!("#{} {}", pr.id.number, clean(&pr.title));
        let title = Long::text(Span::styled(title, context.theme.title()));
        let state = Span::styled(state, context.theme.dim());
        let (line, _) = fit_with(Vec::new(), title, vec![state], context.width);
        vec![line, Line::default()]
    }
}

/// The name of the item on the left and its state on the right.
fn title(subject: &Subject, context: &Context) -> Line<'static> {
    let theme = context.theme;
    let (name, text, state) = if let Some(story) = subject.story {
        let name = words::story_key(&story.key, subject.snapshot);
        let parent = story.sub_task_of.as_ref();
        let parent = parent.map(|key| format!("Sub-task of {}: ", clean(&key.0)));
        (
            name,
            parent.unwrap_or_default() + &clean(&story.title),
            Span::raw(clean(&story.status.name)),
        )
    } else if let Some(pr) = subject.prs.first() {
        let name = format!("#{}", pr.id.number);
        (name, clean(&pr.title), Span::raw(words::pr_state(pr)))
    } else if let Some(run) = subject.run {
        let state = words::run_mark(run.state, theme).span();
        return with_state(context, state, |room| run_title(run, theme, room));
    } else {
        return Line::default();
    };
    let name = Span::styled(format!("{name}  "), theme.key());
    let text = Span::styled(text, theme.title());
    with_state(context, state, |room| fit_line(vec![name, text], room).0)
}

/// A title in the room that the state on the right leaves.
fn with_state(
    context: &Context,
    state: Span<'static>,
    title: impl FnOnce(usize) -> Line<'static>,
) -> Line<'static> {
    let (state, _) = fit_line(vec![state], context.width / 3);
    let left = title(context.width.saturating_sub(state.width() + 2));
    let gap = context.width.saturating_sub(left.width() + state.width());
    let gap = [Span::raw(" ".repeat(gap))];
    Line::from_iter(left.spans.into_iter().chain(gap).chain(state.spans))
}

/// The workflow, repo and branch of a run. The repo gives way first, then the
/// workflow, because the branch can be the version that is deployed.
fn run_title(run: &Run, theme: Theme, room: usize) -> Line<'static> {
    let repo = clean(&run.repo);
    let branch = format!("  {}", clean(&run.branch));
    let others = width("  ") + width(&repo).min(LEAST) + width(&branch);
    let workflow = fit(
        &clean(&run.workflow),
        room.saturating_sub(others).max(LEAST),
    );
    let workflow = Span::styled(format!("{workflow}  "), theme.key());
    let repo = Long::text(Span::styled(repo, theme.title()));
    let branch = Span::styled(branch, theme.title());
    fit_with(vec![workflow], repo, vec![branch], room).0
}

/// Which of the rows with a match has the cursor.
fn found(rows: &[usize], at: usize) -> String {
    match rows.iter().position(|row| *row == at) {
        _ if rows.is_empty() => "no match".into(),
        Some(index) => format!("{} of {}", index + 1, rows.len()),
        None => format!("{} found", rows.len()),
    }
}

/// The area with the empty column on its left, which is there for the cursor.
pub fn with_margin(area: Rect) -> Rect {
    let left = area.x.saturating_sub(1);
    Rect {
        x: left,
        width: area.right() - left,
        ..area
    }
}
