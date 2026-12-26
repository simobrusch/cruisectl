//! What there is to read about one weakened check, or about one point of a dispute.
//!
//! Only our own sentences stand without a bar. All that comes from a repo or from an agent
//! has one, or it could pass for a sentence of ours that asks for a yes.

use crate::clean::clean_code;
use crate::domain::BAR;
use crate::domain::proof::CriterionId;
use crate::domain::review::{
    About, AiFinding, Decision, Described, FindingState, Found, Place, Reply, Weight,
};
use crate::domain::weakened::{ControlFile, Controls, LinePart, WeakChange, Weakened};
use crate::domain::work::{AskedPoint, Dispute, Open};
use crate::ui::screens::words::count;
use crate::ui::text::{chop, clean, wrap};

/// One paragraph or one line, before it is known how wide it can be.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Text {
    Ours(String),
    /// Words of an agent or of the user.
    Quoted(String),
    /// A line of a file, in which each space counts.
    Code(String),
    Gap,
}

impl Text {
    pub fn rows(&self, columns: usize) -> Vec<String> {
        let room = columns.saturating_sub(BAR.chars().count());
        let behind_bar = |rows: Vec<String>| {
            if rows.is_empty() {
                return vec![BAR.into()];
            }
            rows.into_iter().map(|row| format!("{BAR}{row}")).collect()
        };
        match self {
            Self::Ours(text) => wrap(text, columns),
            Self::Quoted(text) => behind_bar(wrap(text, room)),
            Self::Code(text) => behind_bar(chop(text, room)),
            Self::Gap => vec![String::new()],
        }
    }
}

/// Who wrote the code and who reviewed it, as far as that's known.
pub struct Agents {
    pub writer: Option<String>,
    pub reviewer: Option<String>,
}

impl Agents {
    /// Two agents can be the same program, so each has its part beside its name.
    fn writer(&self) -> String {
        named("The writer", self.writer.as_ref())
    }

    fn reviewer(&self) -> String {
        named("The reviewer", self.reviewer.as_ref())
    }
}

fn named(part: &str, name: Option<&String>) -> String {
    name.map_or(part.into(), |name| format!("{part} ({})", clean(name)))
}

fn ours(text: impl Into<String>) -> Text {
    Text::Ours(text.into())
}

fn quoted(text: &str) -> Vec<Text> {
    let lines = text.lines().skip_while(|line| line.trim().is_empty());
    lines.map(|line| Text::Quoted(clean(line))).collect()
}

fn code(text: &str) -> Vec<Text> {
    let text = clean_code(text);
    text.lines().map(|line| Text::Code(line.into())).collect()
}

/// `folder` is the work folder, if it is known.
pub fn of_change(change: &WeakChange, folder: Option<&str>) -> Vec<Text> {
    let mut texts = match change {
        WeakChange::Check(weak) => of_check(weak),
        WeakChange::Controls(controls) => of_files(controls),
    };
    if !change.is_whole() {
        let place = folder.map_or(".".into(), |folder| format!(": {}", clean_code(folder)));
        let text = format!(
            "Not all of it is shown here, but a yes counts for all of it. Look at the changes in \
             the work folder first{place}"
        );
        texts.extend([Text::Gap, ours(text)]);
    }
    texts
}

fn of_check(weak: &Weakened) -> Vec<Text> {
    let place = match weak.line {
        Some(line) if weak.is_old_line => format!("It was at line {line} of this file:"),
        Some(line) => format!("At line {line} of this file:"),
        None => "In this file:".into(),
    };
    let mut texts = quoted(&clean_code(&weak.words));
    texts.extend([Text::Gap, ours(place), Text::Code(clean_code(&weak.path))]);
    for (when, text) in [("Before:", &weak.was), ("After:", &weak.now)] {
        if !text.trim().is_empty() {
            texts.extend([Text::Gap, ours(when)]);
            texts.extend(code(text));
        }
    }
    texts
}

fn of_files(controls: &Controls) -> Vec<Text> {
    let all = controls.files.len() + controls.more;
    let start = match all {
        1 => "This file decides what is checked, and it has changed.".into(),
        all => format!("These {all} files decide what is checked, and they have changed."),
    };
    let mut texts = vec![ours(start)];
    for file in &controls.files {
        texts.push(Text::Gap);
        texts.extend(of_file(file));
    }
    if controls.more > 0 {
        let more = count(
            controls.more,
            "more file has no room here.",
            "more files have no room here.",
        );
        texts.extend([Text::Gap, ours(more)]);
    }
    texts
}

fn of_file(file: &ControlFile) -> Vec<Text> {
    let mut texts = vec![Text::Code(clean_code(&file.path))];
    if let Some(old) = &file.old_path {
        texts.extend([
            ours("Before, it was this file:"),
            Text::Code(clean_code(old)),
        ]);
    }
    texts.extend(file.words.iter().map(|words| ours(clean(words))));
    for line in &file.lines {
        let below = line.below.iter();
        texts.extend(below.map(|below| Text::Code(format!("      {}", joined(below)))));
        let mark = if line.is_new { '+' } else { '-' };
        let text = format!("{mark}{:>4} {}", line.number, joined(&line.parts));
        texts.push(Text::Code(text));
    }
    let hidden = [
        (file.hidden_old, "old line", "old lines"),
        (file.hidden_new, "new line", "new lines"),
    ];
    let hidden = hidden.into_iter().filter(|(number, ..)| *number > 0);
    let hidden: Vec<String> = hidden
        .map(|(number, one, more)| count(number, one, more))
        .collect();
    if !hidden.is_empty() {
        texts.push(ours(format!("Not shown here: {}.", hidden.join(" and "))));
    }
    texts
}

fn joined(parts: &[LinePart]) -> String {
    let part = |part: &LinePart| match part.skipped {
        0 => clean_code(&part.text),
        skipped => {
            let left_out = count(skipped, "character", "characters");
            format!(" [{left_out}] {}", clean_code(&part.text))
        }
    };
    parts.iter().map(part).collect()
}

/// What an agent said when its last run ended. It can explain the change, or something else.
pub fn last_words(writer: &str, words: &str) -> Vec<Text> {
    if words.trim().is_empty() {
        return Vec::new();
    }
    let start = format!("{writer} said this at the end of its last run:");
    [Text::Gap, ours(start)]
        .into_iter()
        .chain(quoted(words))
        .collect()
}

/// `criteria` are those of the story as it is now, if it is loaded.
pub fn of_point(
    asked: &AskedPoint,
    dispute: &Dispute,
    agents: &Agents,
    criteria: Option<&[String]>,
) -> Vec<Text> {
    let mut texts = match &asked.finding {
        Some(finding) => of_finding(asked, finding, agents, criteria),
        None => vec![ours(match asked.point {
            Open::Remark(_) => "What the comment of the other AI says can't be read any more.",
            _ => {
                "What the reviewer has found can't be read any more, so no agent can fix it. \
                  You can only leave it for a reason."
            }
        })],
    };
    if let Some(reason) = &asked.reason {
        let start = format!("{} says why this is wrong:", agents.writer());
        texts.extend([Text::Gap, ours(start)]);
        texts.extend(quoted(reason));
    }
    if let Some(finding) = &asked.finding {
        texts.extend(of_reply(finding, agents));
    }
    texts.extend(of_answer(asked));
    texts.extend(of_review(dispute, agents));
    texts
}

fn of_finding(
    asked: &AskedPoint,
    finding: &AiFinding,
    agents: &Agents,
    criteria: Option<&[String]>,
) -> Vec<Text> {
    let reviewer = agents.reviewer();
    let start = match (&asked.point, finding.weight) {
        // Our reviewer has only judged what the writer says about it.
        (Open::Remark(_), _) => "Another AI wrote this about the pull request:".into(),
        (_, Weight::High) => format!("{reviewer} has found this and calls it important:"),
        (_, Weight::Low) => format!("{reviewer} has found this and calls it less important:"),
    };
    let mut texts = vec![ours(start)];
    texts.extend(quoted(finding.words.as_str()));
    let about = match finding.about {
        About::Code => None,
        About::NotDone => {
            Some("The pull request is said to tell of something that the change doesn't do.")
        }
        About::NotDescribed => {
            Some("The change is said to do something that the pull request doesn't tell.")
        }
    };
    texts.extend(about.map(ours));
    if let Some(place) = &finding.place {
        texts.push(Text::Gap);
        texts.extend(of_place(place));
    }
    if let Some(criterion) = &finding.criterion {
        let is_it = |text: &&String| CriterionId::of(text) == *criterion;
        texts.push(Text::Gap);
        match criteria.map(|criteria| criteria.iter().find(is_it)) {
            Some(Some(text)) => {
                texts.push(ours(
                    "Because of it, this criterion of the story isn't met:",
                ));
                texts.extend(quoted(text));
            }
            Some(None) => texts.push(ours(
                "Because of it, a criterion of the story isn't met. cruisectl can't find that \
                 one in the story any more.",
            )),
            None => texts.push(ours(
                "Because of it, a criterion of the story isn't met. The story isn't loaded here, \
                 so cruisectl can't show which one.",
            )),
        }
    }
    texts
}

fn of_place(place: &Place) -> Vec<Text> {
    let start = match place.line {
        Some(line) => format!("It names line {line} of this file:"),
        None => "It names this file:".into(),
    };
    let doubt = match place.found {
        Found::Yes => None,
        Found::NoFile => Some("The pull request changes no such file."),
        Found::NoLine => Some("The file has no such line."),
        Found::Unread => Some("cruisectl couldn't look into this file."),
    };
    let mut texts = vec![ours(start), Text::Code(clean_code(&place.path))];
    texts.extend(doubt.map(ours));
    texts
}

/// What the reviewer says to the reason. That it says nothing must not read like a yes.
fn of_reply(finding: &AiFinding, agents: &Agents) -> Vec<Text> {
    let reviewer = agents.reviewer();
    let mut texts = Vec::new();
    if let FindingState::Rejected { reply, .. } = &finding.state {
        let text = match reply {
            Reply::NotYet => format!("{reviewer} hasn't looked at that reason yet."),
            Reply::No => format!(
                "{reviewer} hasn't agreed: it still sees the problem, can't tell, or said \
                 nothing about it."
            ),
            Reply::Agrees => format!("{reviewer} agrees with that reason."),
        };
        texts.extend([Text::Gap, ours(text)]);
    }
    if let Some(more) = &finding.more {
        texts.extend([Text::Gap, ours(format!("{reviewer} adds:"))]);
        texts.extend(quoted(more.as_str()));
    }
    texts
}

/// What the user has said about it before.
fn of_answer(asked: &AskedPoint) -> Vec<Text> {
    if asked.is_answer_lost {
        let text = "You have decided about this before, but that can't be read any more.";
        return vec![Text::Gap, ours(text)];
    }
    let decision = asked.finding.as_ref().and_then(|one| one.decision.as_ref());
    match decision {
        None => Vec::new(),
        Some(Decision::Wants) => {
            vec![
                Text::Gap,
                ours("You have wanted this to be fixed before. It is still open."),
            ]
        }
        Some(Decision::Rejects(reason)) => {
            let mut texts = vec![Text::Gap, ours("You have left this before, because:")];
            texts.extend(quoted(reason.as_str()));
            texts
        }
    }
}

/// How far the review can be trusted.
fn of_review(dispute: &Dispute, agents: &Agents) -> Vec<Text> {
    let reviewer = agents.reviewer();
    let mut texts = Vec::new();
    if !dispute.checked.is_empty() {
        texts.extend([Text::Gap, ours(format!("{reviewer} looked at this:"))]);
        texts.extend(dispute.checked.iter().flat_map(|one| quoted(one)));
    }
    let left_out = &dispute.left_out;
    let more = [
        (left_out.high, "important finding", "important findings"),
        (
            left_out.low,
            "less important finding",
            "less important findings",
        ),
        (left_out.checked, "part that it saw", "parts that it saw"),
    ];
    let more = more.into_iter().filter(|(number, ..)| *number > 0);
    let more: Vec<String> = more
        .map(|(number, one, more)| count(number, one, more))
        .collect();
    if !more.is_empty() {
        let text = format!(
            "Its answer was too long. Left out here: {}.",
            more.join(", ")
        );
        texts.extend([Text::Gap, ours(text)]);
    }
    let description = match dispute.description {
        None | Some(Described::Fits) => None,
        Some(Described::Differs) => Some("says that the description doesn't fit the change."),
        Some(Described::Unsure) => Some("can't tell whether the description fits the change."),
    };
    if let Some(text) = description {
        texts.extend([Text::Gap, ours(format!("{reviewer} {text}"))]);
    }
    texts
}
