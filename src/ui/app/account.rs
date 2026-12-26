//! What goes away when the data is of another Jira account.

use super::App;
use super::panes::LIST;
use crate::domain::JiraAccount;

const STORY_CLOSED: &str = "The Jira account changed, so the open story is closed.";

impl App {
    /// Nothing of the old account may be shown or sent any more. The new one can
    /// have stories with the same keys.
    pub(super) fn forget_account(&mut self) {
        // Even the same key would be another story.
        self.hits.clear();
        self.last_click = None;
        self.undo = None;
        for page in &mut self.pages {
            page.screen.forget_items();
        }
        for sent in &mut self.sent {
            sent.forget_account();
        }
        self.close_agent_form();
        self.dialogs.retain(|dialog| !dialog.is_about_story());
        self.offers.retain(|offer| !offer.is_about_story());
        self.way.clear();
        let detail = self.detail.as_ref();
        if detail.is_some_and(|detail| detail.reading().is_some()) {
            self.close_detail(STORY_CLOSED);
            self.follow_story();
        }
        self.forget_shelved_stories();
    }

    fn forget_shelved_stories(&mut self) {
        let stories = self.panes.stories.iter_mut();
        let mut closed = Vec::new();
        for (pane, shelved) in stories {
            shelved.way.clear();
            if shelved.detail.reading().is_some() {
                closed.push(*pane);
            }
        }
        if !closed.is_empty() {
            self.messages.inform(STORY_CLOSED);
        }
        for pane in closed {
            self.panes.set(self.panes.tabs.show(pane, LIST));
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
