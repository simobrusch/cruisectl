//! The story that is open: when to ask for all of it, and its page.

use jiff::Timestamp;

use super::address::Address;
use super::dialogs::Dialog;
use super::menu::Menu;
use super::{App, Effect, Engine, Note};
use crate::domain::{Content, StoryDetails, StoryKey, Unread};
use crate::ports::no_connection;
use crate::protocol::ToEngine;
use crate::ui::browser;
use crate::ui::hits::{RowId, Target};
use crate::ui::screens::detail::Link;
use crate::ui::text::clean;

impl App {
    /// The site of Jira, whose pages may be opened in the browser.
    #[must_use]
    pub fn with_site(self, site: Option<String>) -> Self {
        Self { site, ..self }
    }

    /// Call this after every change and at least once a second.
    pub fn on_tick(&mut self, now: Timestamp) -> Vec<Effect> {
        self.messages.on_tick(now);
        let kept = self.keep_story(now);
        let asked = self.ask_engine(now);
        let told = self.tell_panes(now);
        kept.into_iter().chain(asked).chain(told).collect()
    }

    /// Call this before the program ends.
    pub fn on_end(&mut self) -> Vec<Effect> {
        self.keep_now().into_iter().collect()
    }

    fn ask_engine(&mut self, now: Timestamp) -> Vec<Effect> {
        if self.engine != Engine::Connected {
            return Vec::new();
        }
        let story = self.ask_for_story(now);
        story.into_iter().chain(self.ask_for_look(now)).collect()
    }

    fn ask_for_story(&mut self, now: Timestamp) -> Option<Effect> {
        let reading = self.detail.as_mut()?.reading_mut()?;
        if !reading.is_due(now) {
            return None;
        }
        self.last_ask += 1;
        let known_comments = reading.ask(self.last_ask, now);
        Some(Effect::Send(ToEngine::Details {
            ask: self.last_ask,
            key: reading.key().clone(),
            known_comments,
        }))
    }

    /// What the user sees counts, so the screen behind the detail view waits.
    fn ask_for_look(&mut self, now: Timestamp) -> Option<Effect> {
        let snapshot = self.snapshot.as_ref()?;
        let (wanted, looks) = match &mut self.detail {
            Some(detail) => (detail.looks_at(snapshot), detail.looks_mut()),
            None => {
                let screen = &self.pages[self.open].screen;
                (screen.looks_at(snapshot), &mut self.looks)
            }
        };
        let at = looks.due(wanted, now)?;
        self.last_ask += 1;
        looks.ask(self.last_ask, at.clone(), now);
        Some(Effect::Send(ToEngine::Look {
            ask: self.last_ask,
            at,
        }))
    }

    /// The question may be from the detail view or from the screen behind it.
    pub(super) fn on_look(&mut self, ask: u64, answer: Result<Box<Content>, String>) {
        let detail = self.detail.as_mut();
        let is_new = match detail.filter(|detail| detail.looks().waits_for(ask)) {
            Some(detail) => detail.take_look(ask, answer),
            None => self.looks.answer(ask, answer),
        };
        if is_new {
            self.last_click = None;
        }
    }

    pub(super) fn on_details(
        &mut self,
        ask: u64,
        key: &StoryKey,
        answer: Result<Box<StoryDetails>, Unread>,
    ) {
        let detail = self.detail.as_mut();
        if detail.is_some_and(|detail| detail.read(ask, key, answer)) {
            self.last_click = None;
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
            self.say_no_site();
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

    fn say_no_site(&mut self) {
        let text = if self.demo {
            "The stories of the demo have no page.".into()
        } else {
            no_connection("Jira")
        };
        self.messages.inform(&text);
    }

    /// The links in the row with the cursor, each with its text.
    pub(super) fn links_at_cursor(&self) -> Option<(RowId, Vec<(String, Link)>)> {
        let detail = self.detail.as_ref();
        detail?.links(self.snapshot.as_ref()?)
    }

    pub(super) fn has_link_at_cursor(&self) -> bool {
        let found = self.links_at_cursor();
        found.is_some_and(|(_, links)| !links.is_empty())
    }

    /// Opens the link in the row with the cursor. With several, the user says
    /// which one.
    pub(super) fn open_links(&mut self) -> Vec<Effect> {
        let Some((row, links)) = self.links_at_cursor() else {
            return Vec::new();
        };
        if let [(_, link)] = &links[..] {
            return self.open_link(link);
        }
        let entry = |(number, (text, link)): (usize, (String, Link))| {
            let text = match link {
                Link::Web(address) if !text.contains(&clean(&address)) => {
                    format!("{text} ({})", clean(&address))
                }
                _ => text,
            };
            (text, Target::Row(row.clone(), Some(number)))
        };
        let entries = links.into_iter().enumerate().map(entry).collect();
        let menu = Menu::new("Which link?", entries, self.subject());
        self.dialogs.extend(menu.map(Dialog::Menu));
        Vec::new()
    }

    /// Addresses come from outside, so only pages of Jira are opened.
    pub(super) fn open_link(&mut self, link: &Link) -> Vec<Effect> {
        if matches!(link, Link::Story(key) if self.open_linked(key)) {
            return Vec::new();
        }
        let Some(site) = self.jira_site().map(String::from) else {
            self.say_no_site();
            return Vec::new();
        };
        let page = match link {
            Link::Web(address) => browser::address(address, &site),
            Link::Story(key) => browser::page_of(key, &site),
        };
        let Some(page) = page else {
            let text = format!("This link isn't on {site}, so it wasn't opened.");
            self.messages.inform(&text);
            return Vec::new();
        };
        self.messages.inform("Opening the link in the browser.");
        vec![Effect::Browse(page)]
    }

    /// Shows the address, so that the user can take it elsewhere.
    pub fn on_no_browser(&mut self, address: &str) {
        // Such as that the page is opening.
        self.messages.forget_news();
        self.dialogs
            .push_back(Dialog::Address(Address::new(address, self.mouse)));
    }
}
