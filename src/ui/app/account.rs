//! What goes away when the data is of another Jira account.

use super::App;
use crate::domain::JiraAccount;

const STORY_CLOSED: &str = "The Jira account changed, so the open story is closed.";

impl App {
    /// Nothing of the old account may be shown or sent any more. The new one can
    /// have stories with the same keys.
    pub(super) fn forget_account(&mut self) {
        // Even the same key would be another story.
        self.hits.clear();
        self.last_click = None;
        for page in &mut self.pages {
            page.screen.forget_items();
        }
        for sent in &mut self.sent {
            sent.forget_account();
        }
        self.dialogs.retain(|dialog| !dialog.is_about_story());
        self.way.clear();
        let detail = self.detail.as_ref();
        if detail.is_some_and(|detail| detail.reading().is_some()) {
            self.close_detail(STORY_CLOSED);
        }
    }

    /// Whose data the user sees.
    pub(super) fn account(&self) -> Option<JiraAccount> {
        self.snapshot.as_ref()?.account.clone()
    }

    /// The site of the data, or else the one in the settings.
    pub(super) fn jira_site(&self) -> Option<&str> {
        let account = self.snapshot.as_ref().and_then(|s| s.account.as_ref());
        let site = account.map(|account| &account.site);
        site.or(self.site.as_ref()).map(String::as_str)
    }
}
