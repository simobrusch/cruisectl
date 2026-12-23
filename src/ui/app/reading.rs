//! The story that is open: when to ask for all of it, and its page.

use jiff::Timestamp;

use super::address::Address;
use super::dialogs::Dialog;
use super::{App, Effect, Engine, Note};
use crate::domain::{StoryDetails, StoryKey, Unread};
use crate::ports::no_connection;
use crate::protocol::ToEngine;
use crate::ui::browser;
use crate::ui::text::clean;

impl App {
    /// The site of Jira, whose pages may be opened in the browser.
    #[must_use]
    pub fn with_site(self, site: Option<String>) -> Self {
        Self { site, ..self }
    }

    /// Call this after every change and at least once a second.
    pub fn on_tick(&mut self, now: Timestamp) -> Vec<Effect> {
        let detail = self.detail.as_mut();
        let reading = detail.and_then(|detail| detail.reading_mut());
        let due = reading.filter(|reading| reading.is_due(now));
        let Some(reading) = due.filter(|_| self.engine == Engine::Connected) else {
            return Vec::new();
        };
        self.last_ask += 1;
        let known_comments = reading.ask(self.last_ask, now);
        vec![Effect::Send(ToEngine::Details {
            ask: self.last_ask,
            key: reading.key().clone(),
            known_comments,
        })]
    }

    pub(super) fn on_details(
        &mut self,
        ask: u64,
        key: &StoryKey,
        answer: Result<Box<StoryDetails>, Unread>,
    ) {
        if let Some(detail) = &mut self.detail {
            detail.read(ask, key, answer);
        }
    }

    /// The next tick asks for all of it.
    pub(super) fn read_again(&mut self) {
        let detail = self.detail.as_mut();
        let Some(reading) = detail.and_then(|detail| detail.reading_mut()) else {
            let text = "Only stories can be read again so far.";
            self.messages.inform(text);
            return;
        };
        if self.engine != Engine::Connected {
            self.note = Some(Note::NoEngine);
            return;
        }
        reading.want_all();
        let key = clean(&reading.key().0);
        self.messages.inform(&format!("Reading {key} again."));
    }

    pub(super) fn open_page(&mut self) -> Vec<Effect> {
        let reading = self.detail.as_ref().and_then(|detail| detail.reading());
        let Some(reading) = reading else {
            let text = "Only stories can be opened in the browser so far.";
            self.messages.inform(text);
            return Vec::new();
        };
        let Some(site) = self.jira_site().map(String::from) else {
            let text = if self.demo {
                "The stories of the demo have no page.".into()
            } else {
                no_connection("Jira")
            };
            self.messages.inform(&text);
            return Vec::new();
        };
        let key = reading.key();
        let page = match reading.details() {
            Some(details) => browser::address(&details.url, &site),
            None => browser::page_of(key, &site),
        };
        let key = clean(&key.0);
        let Some(page) = page else {
            let text = format!("The page of {key} isn't on {site}, so it wasn't opened.");
            self.messages.fail(&text);
            return Vec::new();
        };
        self.messages
            .inform(&format!("Opening {key} in the browser."));
        vec![Effect::Browse(page)]
    }

    /// Shows the address, so that the user can take it elsewhere.
    pub fn on_no_browser(&mut self, address: &str) {
        // Such as that the page is opening.
        self.messages.forget_news();
        self.dialogs
            .push_back(Dialog::Address(Address::new(address)));
    }
}
