//! `:ready`: an AI or the user says whether a story can be started, and the open questions
//! become a comment.

use uuid::Uuid;

use super::new_story::What;
use super::{App, Effect};
use crate::domain::{
    AiRequest, Holds, Readiness, ReadyBy, Story, StoryKey, StoryMark, StoryRequest, is_unstarted,
};
use crate::ui::command::{Cmd, ReadyCmd};
use crate::ui::hits::Target;
use crate::ui::text::clean;

const NO_STORY: &str = "Open a story first, or go to one in a list.";
const ONE_AT_A_TIME: &str = "Only one story at a time can be checked. Press Esc to end the \
                             selection, and go to the story.";

/// For the menu that a right click opens.
const CHECK: &str = "Check if it's ready (:ready)";
const STOP: &str = "Stop checking it (:ready)";
const YES: &str = "Call it ready (:ready yes)";
const NO: &str = "Don't call it ready any more (:ready no)";
const ASK: &str = "Ask its open questions in Jira (:ready ask)";

impl App {
    pub(super) fn run_ready(&mut self, cmd: ReadyCmd) -> Vec<Effect> {
        if self.detail.is_none() && self.subject().is_several() {
            self.messages.inform(ONE_AT_A_TIME);
            return Vec::new();
        }
        let Some(key) = self.story_to_comment() else {
            self.messages.inform(NO_STORY);
            return Vec::new();
        };
        match cmd {
            ReadyCmd::Check => self.check_story(key),
            ReadyCmd::Yes => self.say_ready(key, true),
            ReadyCmd::No => self.say_ready(key, false),
            ReadyCmd::Ask => self.ask_questions(key),
        }
    }

    /// The same command again stops it.
    fn check_story(&mut self, key: StoryKey) -> Vec<Effect> {
        if let Some(id) = self.check_under_way(&key) {
            return self.stop_ai(id);
        }
        let request = AiRequest::Check {
            id: Uuid::new_v4(),
            story: key,
            agreed: None,
        };
        let account = self.account();
        self.send_to_ai(account, request)
    }

    fn say_ready(&mut self, key: StoryKey, is_ready: bool) -> Vec<Effect> {
        let name = clean(&key.0);
        let request = StoryRequest::SayReady { key, is_ready };
        self.ask_about_story(request, &name, What::Other)
    }

    /// Opens a comment with the questions. Nothing goes to Jira before the user has sent it.
    fn ask_questions(&mut self, key: StoryKey) -> Vec<Effect> {
        let mark = self.story(&key).and_then(|story| story.mark.as_deref());
        let name = clean(&key.0);
        let questions = match mark {
            Some(mark) if mark.answer.questions.is_empty() => Err(none_open(&name)),
            None => Err(none_open(&name)),
            Some(mark) if mark.holds != Holds::Yes => Err(format!(
                "{name} may have changed since these questions came up. Check it again with \
                 :ready."
            )),
            Some(mark) => Ok(as_comment(&mark.answer.questions)),
        };
        match questions {
            Ok(text) => self.write_questions(key, text),
            Err(why) => {
                self.messages.inform(&why);
                Vec::new()
            }
        }
    }

    pub(super) fn story(&self, key: &StoryKey) -> Option<&Story> {
        let mut stories = self.snapshot.iter().flat_map(|s| &s.stories);
        stories.find(|story| story.key == *key)
    }

    /// What can be done about the story under the cursor. The header has no room for it.
    pub(super) fn ready_entries(&self) -> Vec<(String, Target)> {
        let subject = self.subject();
        let key = self
            .story_to_comment()
            .filter(|_| !self.shows_no_item() && !subject.is_several());
        let story = key.and_then(|key| self.story(&key));
        let Some((snapshot, story)) = self.snapshot.as_ref().zip(story) else {
            return Vec::new();
        };
        let mark = story.mark.as_deref();
        let is_open = is_unstarted(snapshot, story);
        let entry = |cmd, text: &str| (text.to_string(), Target::Cmd(Cmd::Ready(cmd)));
        let is_mine = mark.is_some_and(is_users_word);
        let has_questions =
            |mark: &StoryMark| mark.holds == Holds::Yes && !mark.answer.questions.is_empty();
        let check = match self.check_under_way(&story.key) {
            Some(_) => Some(entry(ReadyCmd::Check, STOP)),
            None => (is_open || mark.is_some()).then(|| entry(ReadyCmd::Check, CHECK)),
        };
        let word = match is_mine {
            true => Some(entry(ReadyCmd::No, NO)),
            false => is_open.then(|| entry(ReadyCmd::Yes, YES)),
        };
        let ask = mark.filter(|mark| has_questions(mark));
        let ask = ask.map(|_| entry(ReadyCmd::Ask, ASK));
        [check, word, ask].into_iter().flatten().collect()
    }
}

fn is_users_word(mark: &StoryMark) -> bool {
    mark.by == ReadyBy::Me && mark.answer.readiness == Readiness::Ready
}

fn none_open(name: &str) -> String {
    format!("Nobody knows of open questions about {name}. :ready checks the story.")
}

/// In Markdown. Without a word of ours, since the questions are in the language of the
/// story.
fn as_comment(questions: &[String]) -> String {
    let lines = (1..).zip(questions);
    let lines = lines.map(|(number, question)| format!("{number}. {}", clean(question)));
    lines.collect::<Vec<_>>().join("\n")
}
