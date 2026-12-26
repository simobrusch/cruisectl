//! What does not work right now, and which services nobody asks because of it.

use std::collections::BTreeMap;

use jiff::Timestamp;

use super::pace::asked_again;
use super::text::one_line;
use crate::domain::Pause;
use crate::ports::PortError;

/// Where a problem comes from. Each source has its own lines, which go away
/// once it works again.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Source {
    Jira,
    GitHub,
    Agents,
    /// The board of another account, which has to go before the next one is saved.
    OldBoard,
    SavedBoard,
    /// If nothing else of the board is new. Comes after the board, since things
    /// are saved in this order.
    SavedAge,
    SavedPrs,
    /// What the user said to remarks.
    SavedAnswers,
    /// What the user said about the stories of pull requests.
    SavedLinks,
    /// What was sent to GitHub.
    SavedDeeds,
    /// The notes of reviews that aren't sent yet.
    SavedReviews,
    /// Texts for GitHub that aren't there yet.
    Texts,
    SavedSessions,
    /// The sessions that cruisectl started itself.
    OwnSessions,
    SavedLog,
    /// Stories in the making.
    Drafts,
    /// Changes of stories that aren't in Jira yet.
    Edits,
    /// Comments and logged time that aren't in Jira yet.
    Posts,
    /// Which drafts became stories.
    Finished,
    /// Logins of agents that an engine before left.
    AgentLogins,
    /// The settings of the works.
    LoopSettings,
    /// The saved data of the works.
    Works,
    /// The answers whether stories can be started.
    SavedMarks,
    /// Texts that were still in the user's editor.
    Editor,
    /// The same for comments.
    PostEditor,
}

#[derive(Default)]
pub struct Trouble {
    problems: BTreeMap<Source, Vec<String>>,
    /// Services that let nobody in, and why. No other error ends that.
    logins: BTreeMap<Source, (Pause, String)>,
    /// Services that named a time.
    pauses: BTreeMap<Source, Pause>,
}

impl Trouble {
    pub fn add(&mut self, source: Source, lines: impl IntoIterator<Item = String>) {
        let lines = lines.into_iter().map(|line| one_line(&line));
        self.problems.entry(source).or_default().extend(lines);
    }

    /// What was wrong with this source is not any more. A rejected login needs
    /// an answer for that.
    pub fn clear(&mut self, source: Source) {
        self.problems.remove(&source);
    }

    /// Nothing is known about this source any more, not even a pause.
    pub fn forget(&mut self, source: Source) {
        self.clear(source);
        self.end_rejection(source);
        self.end_pause(source);
    }

    pub fn is_in(&self, source: Source) -> bool {
        self.problems.get(&source).is_some_and(|x| !x.is_empty())
    }

    /// Each line once, being offline first.
    pub fn lines(&self, offline: bool) -> Vec<String> {
        let offline = offline.then(|| PortError::Offline.to_string());
        let logins = self.logins.values().map(|(_, line)| line);
        let problems = self.problems.values().flatten();
        let mut lines: Vec<String> = Vec::new();
        for line in offline.iter().chain(logins).chain(problems) {
            if !lines.contains(line) {
                lines.push(line.clone());
            }
        }
        lines
    }

    pub fn pauses(&self) -> Vec<Pause> {
        let logins = self.logins.values().map(|(pause, _)| pause);
        logins.chain(self.pauses.values()).cloned().collect()
    }

    /// Replaces what was wrong with this source by what the answer says.
    pub fn accept<T>(
        &mut self,
        source: Source,
        service: &str,
        answer: Result<T, PortError>,
    ) -> Option<T> {
        self.clear(source);
        self.pauses.remove(&source);
        let error = match answer {
            Ok(data) => {
                self.logins.remove(&source);
                return Some(data);
            }
            Err(error) => error,
        };
        let pause = |until, is_shortened| Pause {
            service: service.into(),
            until,
            is_shortened,
        };
        match error {
            // The UI tells the time, since only it knows the time zone.
            PortError::Busy { until } => {
                let (until, is_earlier) = asked_again(until, Timestamp::now());
                self.pauses.insert(source, pause(Some(until), is_earlier));
            }
            PortError::Login { .. } => {
                let line = one_line(&format!("{service}: {error}"));
                self.logins.insert(source, (pause(None, false), line));
            }
            // Told by the state, which also knows it from changes.
            PortError::Offline if source == Source::Jira => {}
            _ => self.add(source, [error.to_string()]),
        }
        None
    }

    /// Returns whether the service had let nobody in.
    pub fn end_rejection(&mut self, source: Source) -> bool {
        self.logins.remove(&source).is_some()
    }

    /// Returns whether there was a pause with a known end.
    pub fn end_pause(&mut self, source: Source) -> bool {
        self.pauses.remove(&source).is_some()
    }
}
