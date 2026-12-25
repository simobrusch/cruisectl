//! Throws a comment away, once the user knows what goes with it.

use super::{App, Effect, Engine, What};
use crate::domain::PostRequest;
use crate::ui::app::Note;

const MAY_BE_THERE: &str = "Jira may have this already, because its answer got lost. Then it \
                            stays there.\nThrow the text away here?";

impl App {
    pub(super) fn drop_post_question(&mut self) -> &'static str {
        let sheet = self.posting().and_then(|posting| posting.sheet.as_ref());
        if sheet.is_some_and(|sheet| sheet.page().may_be_there) {
            MAY_BE_THERE
        } else {
            "Throw this text away?"
        }
    }

    pub(super) fn throw_post_away(&mut self) -> Vec<Effect> {
        // The user can still say no to what the engine says would be lost.
        let saved = self.keep_post_now();
        let Some(posting) = self.posting() else {
            return Vec::new();
        };
        let (account, seen) = (posting.account.clone(), posting.saves.seen().to_vec());
        let sheet = posting.sheet.as_ref();
        let known = sheet.map(|sheet| (sheet.id, sheet.page().may_be_there));
        self.close_posting();
        let is_connected = self.engine == Engine::Connected;
        let Some((id, confirmed)) = known.filter(|_| is_connected) else {
            return Vec::new();
        };
        let request = PostRequest::Drop {
            id,
            seen,
            confirmed,
            texts: Vec::new(),
        };
        let dropped = self.ask_post(account, request, What::Drop);
        saved.into_iter().chain([dropped]).collect()
    }

    pub(super) fn drop_known_post(&mut self, request: PostRequest) -> Vec<Effect> {
        if self.engine != Engine::Connected {
            self.note = Some(Note::NoEngine);
            return Vec::new();
        }
        let account = self.account();
        vec![self.ask_post(account, request, What::Drop)]
    }
}
