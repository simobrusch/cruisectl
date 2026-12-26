//! A comment that begins with the open questions about a story. An AI wrote them, so nothing
//! of it goes to Jira before the user has seen the whole text and said yes to it.

use super::{App, Effect, Posting};
use crate::domain::{PostKind, PostPage, PostRequest, StoryKey, quoted};
use crate::ui::screens::post::title;

impl Posting {
    /// Adds the questions, without a word of the user getting lost.
    pub(super) fn prefill(&mut self, page: &mut PostPage) {
        let Some(questions) = &self.prefilled else {
            return;
        };
        let text = &mut page.input.text;
        // A draft from before can have them already.
        if text.contains(questions.as_str()) {
            return;
        }
        if text.trim().is_empty() {
            text.clone_from(questions);
        } else {
            *text = format!("{}\n\n{questions}", text.trim_end());
        }
        (self.is_dirty, self.is_typed) = (true, true);
    }
}

impl App {
    pub(in crate::ui::app) fn write_questions(
        &mut self,
        key: StoryKey,
        questions: String,
    ) -> Vec<Effect> {
        let kind = PostKind::Comment;
        let heading = title(&key.0, &kind);
        let effects = self.open_post(PostRequest::Start { key, kind }, &heading);
        if let Some(posting) = self.posting().filter(|_| !effects.is_empty()) {
            posting.prefilled = Some(questions);
        }
        effects
    }

    /// The question before a comment is sent. If words of an AI can be in the comment, it
    /// shows all of it: the form has room for a few rows only. That holds for each draft from
    /// before too, because nobody knows any more who wrote what in it.
    pub(super) fn with_whole_text(&mut self, question: String) -> String {
        let Some(posting) = self.posting() else {
            return question;
        };
        let is_prefilled = posting.prefilled.is_some();
        let Some(sheet) = &posting.sheet else {
            return question;
        };
        if !is_prefilled && !sheet.page().is_kept {
            return question;
        }
        let text = sheet.input().text;
        format!("{question}\nThis is the whole text:\n{}", quoted(&text))
    }
}
