//! What a program causes besides a change of its screen.

use super::filter::Copied;
use super::report::{Report, Status};

/// More answers at once are dropped. No program asks that much.
const MAX_ANSWERS: usize = 16 * 1024;
/// Without those that clear something. They would leave a wrong status behind,
/// and there are never more than the input has room for.
const MAX_REPORTS: usize = 64;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Effect {
    /// For the input of the program, before anything that the user types.
    Answer(Vec<u8>),
    Bell,
    /// A notification: one line of plain text.
    Attention(String),
    Report(Report),
    /// The program wants this text in the clipboard. Ask the user first.
    CopyRequest(String),
    /// The same with a text of more than 1 MB, which isn't kept.
    CopyTooLong,
    /// The emulator crashed. The screen stays as it was, for good.
    Broken,
}

/// The effects of one piece of output. Only the newest of a kind counts, so a
/// flood of them stays small.
#[derive(Debug, Default)]
pub(super) struct Effects {
    answers: Vec<u8>,
    bell: bool,
    attention: Option<String>,
    reports: Vec<Report>,
    copy: Option<Copied>,
    broken: bool,
}

impl Effects {
    pub(super) fn answer(&mut self, answer: &str) {
        if self.answers.len() + answer.len() <= MAX_ANSWERS {
            self.answers.extend_from_slice(answer.as_bytes());
        }
    }

    pub(super) fn bell(&mut self) {
        self.bell = true;
    }

    pub(super) fn attention(&mut self, text: String) {
        self.attention = Some(text);
    }

    pub(super) fn report(&mut self, report: Report) {
        if report.id.is_empty() && report.status == Status::Clear {
            self.reports.clear();
        }
        self.reports.retain(|before| before.id != report.id);
        self.reports.push(report);
        let mut others = self.reports.iter().enumerate().rev();
        let too_many = others
            .by_ref()
            .filter(|(_, report)| report.status != Status::Clear)
            .nth(MAX_REPORTS);
        if let Some((index, _)) = too_many {
            self.reports.remove(index);
        }
    }

    pub(super) fn copy(&mut self, text: Copied) {
        self.copy = Some(text);
    }

    pub(super) fn broken(&mut self) {
        self.broken = true;
    }

    pub(super) fn into_list(self) -> Vec<Effect> {
        let answers = (!self.answers.is_empty()).then_some(Effect::Answer(self.answers));
        let mut list: Vec<_> = answers.into_iter().collect();
        list.extend(self.bell.then_some(Effect::Bell));
        list.extend(self.attention.map(Effect::Attention));
        list.extend(self.reports.into_iter().map(Effect::Report));
        list.extend(self.copy.map(|copied| match copied {
            Copied::Text(text) => Effect::CopyRequest(text),
            Copied::TooLong => Effect::CopyTooLong,
        }));
        list.extend(self.broken.then_some(Effect::Broken));
        list
    }
}

#[cfg(test)]
mod tests;
