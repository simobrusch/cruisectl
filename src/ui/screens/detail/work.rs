//! What an agent does with a story by itself: what it asks, what it has done and what that
//! has cost.

use jiff::Timestamp;
use ratatui::style::Style;
use ratatui::text::Span;

use super::Context;
use super::doc::{Doc, GAP};
use super::shorten::Long;
use super::words::{POINT, age, count, duration, price, work_mark};
use crate::domain::work::{
    Hold, HowEnded, Need, PastStep, Phase, RunNotes, SeenPlan, SeenTests, Spent, Step, TestsEnd,
    WorkId, WorkPage, WorkView,
};
use crate::domain::{BAR, Subject};
use crate::ui::screens::looks::Looks;
use crate::ui::text::clean;

/// For texts that belong to the row above.
const INDENT: usize = 2;
/// If the settings of the work name no agent.
const AN_AGENT: &str = "An agent";

/// All parts of the text about a work begin with this name.
pub fn part(id: WorkId) -> String {
    format!("work {}", id.0)
}

/// The name of the agent, to say something about it.
pub fn agent(work: &WorkView) -> String {
    work.agent.as_deref().map_or(AN_AGENT.into(), clean)
}

pub fn draw(doc: &mut Doc, work: &WorkView, looks: &Looks, context: &Context) {
    let name = part(work.id);
    doc.part(&*name);
    let (agent, rest) = head(work, context);
    doc.line_with(Vec::new(), agent, rest);
    draw_question(doc, work);
    draw_left(doc, work);
    let page = looks.work(work.id);
    let tests = page.and_then(|page| page.tests.as_ref());
    // Whoever answers has to know what the tests lacked.
    let is_about_tests = asks_about_tests(work);
    let asked = tests.filter(|_| is_about_tests);
    if let Some(tests) = asked {
        doc.part(format!("{name} tests"));
        draw_tests(doc, tests, context);
    }
    doc.part(format!("{name} facts"));
    doc.gap();
    draw_facts(doc, work, page, context);
    let state = looks.state(&Subject::Work(work.id), context.now, context.theme);
    if let Some((text, style)) = state {
        doc.gap();
        doc.wrapped(Span::raw(""), &text, style);
    }
    let unread = page.into_iter().flat_map(|page| &page.unread);
    for text in unread {
        doc.gap();
        doc.wrapped(Span::raw(""), &format!("! {text}"), doc.theme.warning());
    }
    if let Some(notes) = &work.last_run {
        doc.part(format!("{name} notes"));
        draw_notes(doc, notes, page);
    }
    if let Some(tests) = tests.filter(|_| !is_about_tests) {
        doc.part(format!("{name} tests"));
        draw_tests(doc, tests, context);
    }
    let Some(page) = page else {
        return;
    };
    doc.part(format!("{name} steps"));
    draw_steps(doc, page, work, context);
    if let Some(plan) = &page.plan {
        doc.part(format!("{name} plan"));
        draw_plan(doc, plan, context);
    }
}

/// The agent with its state and the repo. Both are in the first row, since a story can have
/// a work in each of several repos.
pub fn head(work: &WorkView, context: &Context) -> (Long, Vec<Span<'static>>) {
    let dim = context.theme.dim();
    let since = age(context.now, work.since);
    let rest = vec![
        Span::raw(GAP),
        work_mark(work, context.theme).span(),
        Span::styled(format!("{GAP}{since}"), dim),
        Span::styled(format!("{GAP}{}", clean(&work.repo)), dim),
    ];
    (Long::text(Span::raw(agent(work))), rest)
}

/// Every time that the text says, so that it is made anew when one of them reads differently.
pub fn times(work: &WorkView, looks: &Looks, context: &Context) -> Vec<String> {
    let age = |since: Timestamp| age(context.now, since);
    let state = looks.state(&Subject::Work(work.id), context.now, context.theme);
    let wait = work.wait.iter();
    let wait = wait.flat_map(|wait| {
        [
            Some(age(wait.since)),
            wait.until.map(|end| left(end, context)),
        ]
    });
    let own = [Some(age(work.since)), state.map(|(text, _)| text)];
    let page = looks.work(work.id).into_iter().flat_map(|page| {
        let steps = page.steps.iter().map(|step| step.began);
        let others = [
            page.story_changed,
            page.plan.as_ref().map(|plan| plan.at),
            page.tests.as_ref().map(|tests| tests.at),
        ];
        steps.chain(others.into_iter().flatten())
    });
    let page = page.map(|at| Some(age(at)));
    own.into_iter().chain(wait).chain(page).flatten().collect()
}

/// How long it is until then.
fn left(end: Timestamp, context: &Context) -> String {
    age(end, context.now)
}

fn asks_about_tests(work: &WorkView) -> bool {
    match &work.hold {
        Some(Hold::Needs(need)) => match need {
            Need::TestsRed => true,
            Need::StepFailed { step, .. } | Need::StepLimit { step, .. } => *step == Step::Test,
            _ => false,
        },
        _ => false,
    }
}

/// What the user has to know before they say what comes next.
fn draw_question(doc: &mut Doc, work: &WorkView) {
    let warning = doc.theme.warning();
    if let Some(trouble) = &work.trouble {
        doc.gap();
        doc.wrapped(Span::raw(""), &format!("! {trouble}"), warning);
    }
    let Some(hold) = &work.hold else {
        return;
    };
    doc.gap();
    doc.wrapped(Span::raw(""), &hold.to_string(), warning);
    draw_whole(doc, &hold.details(), &hold.unsaid());
}

/// What the words of a question have no room for.
fn draw_whole(doc: &mut Doc, details: &[String], unsaid: &[String]) {
    for text in details {
        doc.wrapped(Span::raw(POINT), text, Style::new());
    }
    for text in unsaid {
        doc.gap();
        doc.quoted(0, text);
    }
}

/// What a work that is over has left behind has to be shown.
fn draw_left(doc: &mut Doc, work: &WorkView) {
    let Some(left) = work.left.as_ref().filter(|_| work.phase.is_over()) else {
        return;
    };
    doc.gap();
    warn(doc, &left.to_string());
    draw_whole(doc, &left.details(), &left.unsaid());
}

fn draw_facts(doc: &mut Doc, work: &WorkView, page: Option<&WorkPage>, context: &Context) {
    let theme = doc.theme;
    if let Some(title) = page.and_then(|page| page.title.as_ref()) {
        doc.long_field("Story", title, Style::new());
    }
    if let Some(changed) = page.and_then(|page| page.story_changed) {
        let text = format!(
            "Somebody changed it {}, after an agent had read it.",
            ago(changed, context)
        );
        doc.long_field("", &text, theme.warning());
    }
    let phase = match work.phase {
        Phase::Queued => match work.place {
            Some(place) => format!("waits to begin, as number {}", place + 1),
            None => "waits to begin".into(),
        },
        Phase::Doing(step) => step.to_string(),
        Phase::Checking => "waiting for GitHub".into(),
        Phase::Clean => "ready for the team".into(),
        Phase::WithTeam => "with the team".into(),
        Phase::Merged => "merged".into(),
        Phase::Dropped => "dropped".into(),
    };
    doc.field("Step", vec![Span::raw(phase)]);
    if let Some(wait) = &work.wait {
        let since = format!("{GAP}since {}", age(context.now, wait.since));
        let until = wait.until;
        let until = until.map(|until| format!(", for {} more", left(until, context)));
        let why = Long::text(Span::raw(wait.why.to_string()));
        let rest = doc.dim(since + &until.unwrap_or_default());
        doc.field_with("Waits", why, vec![rest]);
    }
    if work.round > 0 {
        doc.field("Round", vec![Span::raw(work.round.to_string())]);
    }
    let branch = Long::path(Span::raw(clean(&work.branch)));
    doc.field_with("Branch", branch, Vec::new());
    if let Some(folder) = page.and_then(|page| page.folder.as_ref()) {
        let folder = Long::path(Span::raw(clean(folder)));
        doc.field_with("Work folder", folder, Vec::new());
    }
    if let Some(pr) = &work.pr {
        let number = Span::raw(format!("#{}", pr.number));
        let repo = Long::path(Span::raw(clean(&pr.repo)));
        doc.field_with("Pull request", repo, vec![number]);
    }
    let used = used(&work.spent);
    if !used.is_empty() {
        doc.field_list("Used", used.into_iter().map(Span::raw).collect());
    }
}

/// The time, the turns and the price, as far as they are known.
fn used(spent: &Spent) -> Vec<String> {
    let time = (spent.seconds > 0).then(|| time(spent));
    let turns = spent.turns.and_then(|turns| usize::try_from(turns).ok());
    let turns = turns.map(|turns| count(turns, "turn", "turns"));
    [time, turns, price(spent)].into_iter().flatten().collect()
}

fn time(spent: &Spent) -> String {
    duration(u32::try_from(spent.seconds).unwrap_or(u32::MAX))
}

fn ago(since: Timestamp, context: &Context) -> String {
    match age(context.now, since).as_str() {
        "now" => "just now".into(),
        age => format!("{age} ago"),
    }
}

/// What the program did besides its work, or wanted to do.
fn draw_notes(doc: &mut Doc, notes: &RunNotes, page: Option<&WorkPage>) {
    let RunNotes {
        step,
        words,
        refused,
        blocked,
        left_out,
        about_login,
        is_memory_open,
    } = notes;
    let is_quiet = words.trim().is_empty() && about_login.is_none() && !is_memory_open;
    if is_quiet
        && [refused, blocked, left_out]
            .iter()
            .all(|list| list.is_empty())
    {
        return;
    }
    let mut steps = page.into_iter().flat_map(|page| &page.steps);
    let step = steps.find(|past| past.id == *step);
    let step = step.map(|past| past.step.to_string()).unwrap_or_default();
    doc.gap();
    doc.heading("Last run of the agent", &step);
    if !words.trim().is_empty() {
        doc.quoted(0, words);
    }
    let warning = doc.theme.warning();
    for text in refused {
        warn(doc, &format!("It wasn't allowed to do this: {text}"));
    }
    for text in blocked {
        warn(doc, text);
    }
    if !left_out.is_empty() {
        let names = left_out.join(", ");
        let text = format!("It didn't use these proxies of your settings: {names}");
        doc.wrapped(Span::raw(""), &text, Style::new());
    }
    if let Some(text) = about_login {
        doc.wrapped(Span::raw(""), text, warning);
    }
    if *is_memory_open {
        warn(doc, NO_MEMORY_LIMIT);
    }
}

const NO_MEMORY_LIMIT: &str = "Nothing limited its memory.";

fn warn(doc: &mut Doc, text: &str) {
    let style = doc.theme.warning();
    doc.wrapped(Span::styled("! ", style), text, style);
}

fn draw_tests(doc: &mut Doc, tests: &SeenTests, context: &Context) {
    doc.gap();
    doc.heading("Last tests", &ago(tests.at, context));
    let Some(command) = &tests.command else {
        doc.prose_note(
            "Your settings name no test command for this repo, so nobody has tested it.",
        );
        return;
    };
    let theme = doc.theme;
    doc.field_with("Command", Long::text(Span::raw(clean(command))), Vec::new());
    let (text, style) = match tests.how {
        TestsEnd::Passed => ("✓ passed".into(), theme.good()),
        TestsEnd::Code(code) => (format!("✗ failed with exit code {code}"), theme.danger()),
        TestsEnd::Signal => ("✗ were ended from outside".into(), theme.danger()),
        TestsEnd::TimeUp => ("✗ took too long".into(), theme.danger()),
        TestsEnd::NotRun => ("? didn't start".into(), theme.warning()),
    };
    doc.field("Result", vec![Span::styled(text, style)]);
    for text in &tests.blocked {
        warn(doc, text);
    }
    if tests.is_memory_open {
        warn(doc, NO_MEMORY_LIMIT);
    }
    if tests.output.trim().is_empty() {
        doc.note("They wrote nothing.");
    } else {
        doc.gap();
        let lead = doc.dim(BAR);
        doc.recorded_behind(&lead, &tests.output, Style::new());
    }
}

fn draw_steps(doc: &mut Doc, page: &WorkPage, work: &WorkView, context: &Context) {
    doc.gap();
    doc.heading("Steps", "the newest first");
    if page.steps.is_empty() && page.unread.is_empty() {
        doc.note("No step has begun yet.");
    }
    let newest = page.steps.last().map(|step| step.id);
    for step in page.steps.iter().rev() {
        // Nobody knows about another one without an end whether it still runs.
        let runs = Some(step.id) == newest && work.step == Some(step.step);
        draw_step(doc, step, runs, context);
    }
    if page.earlier > 0 {
        doc.note(&count(page.earlier, "earlier step", "earlier steps"));
    }
}

fn draw_step(doc: &mut Doc, past: &PastStep, runs: bool, context: &Context) {
    let theme = doc.theme;
    let how = past.end.as_ref().map(|end| &end.how);
    let (symbol, style, text) = match how {
        None if runs => ("●", theme.active(), None),
        None => ("?", theme.warning(), Some("Nobody has seen how it ended.")),
        Some(HowEnded::Unknown) => {
            let text = "It isn't known how it ended.";
            ("?", theme.warning(), Some(text))
        }
        Some(HowEnded::Done) => ("✓", theme.good(), None),
        Some(HowEnded::Found(text)) => ("!", theme.warning(), Some(&**text)),
        Some(HowEnded::Failed(text)) => ("✗", theme.danger(), Some(&**text)),
    };
    let took = past.end.as_ref().map(|end| {
        let seconds = end.at.duration_since(past.began).as_secs().max(0);
        duration(u32::try_from(seconds).unwrap_or(u32::MAX))
    });
    let price = past.end.as_ref().and_then(|end| price(end.spent.as_ref()?));
    let rest = [Some(ago(past.began, context)), took, price];
    let rest = rest.into_iter().flatten();
    let rest = rest.map(|text| doc.dim(format!("{GAP}{text}"))).collect();
    let mark = Span::styled(format!("{symbol} "), style);
    doc.line_with(
        vec![mark],
        Long::text(Span::raw(past.step.to_string())),
        rest,
    );
    if let Some(text) = text {
        doc.quoted(INDENT, text);
    }
}

fn draw_plan(doc: &mut Doc, plan: &SeenPlan, context: &Context) {
    doc.gap();
    doc.heading("Plan", &ago(plan.at, context));
    if plan.is_old {
        warn(doc, "The story has changed since.");
    }
    doc.quoted(0, &plan.text);
}
