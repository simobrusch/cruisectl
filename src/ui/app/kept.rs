//! What a closed form says about its text: that it's kept, but only once the
//! engine has saved it.

use super::App;

const SAVING: &str = "Saving...";
/// Here, neither `:unsent` nor the board show it.
const ELSEWHERE: &str = "Kept as a draft, in its own account.";
const UNKNOWN: &str = "It's unclear whether your last words were saved. Look at the draft again.";

impl App {
    /// What to say now that a form has closed. If the engine still saves its text,
    /// `later` gets the words for then.
    pub(super) fn kept_or_wait(text: String, later: Option<&mut Option<String>>) -> String {
        match later {
            Some(later) => {
                *later = Some(text);
                SAVING.into()
            }
            None => text,
        }
    }

    /// The engine has saved the text of a closed form, but maybe not as the user
    /// thinks: `moved` says why.
    pub(super) fn say_kept(&mut self, kept: Option<&str>, moved: Option<&str>, is_foreign: bool) {
        if let Some(why) = moved {
            self.end_saving(kept);
            self.messages.fail(why);
        } else if let Some(kept) = kept {
            self.messages
                .inform(if is_foreign { ELSEWHERE } else { kept });
        }
    }

    /// Something else became of the text of a closed form.
    pub(super) fn end_saving(&mut self, kept: Option<&str>) {
        if kept.is_some() {
            self.messages.forget_news();
        }
    }

    /// The engine ended before it said whether it saved the text.
    pub(super) fn say_unknown_save(&mut self) {
        self.messages.forget_news();
        self.messages.fail(UNKNOWN);
    }
}
