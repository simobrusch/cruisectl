//! The story that is open: when to ask for all of it, and its page.

use jiff::Timestamp;

use super::address::Address;
use super::dialogs::Dialog;
use super::menu::Menu;
use super::{App, Effect, Engine, Note};
use crate::domain::{Content, StoryDetails, StoryKey, Subject, Unread};
use crate::ports::no_connection;
use crate::protocol::ToEngine;
use crate::ui::browser;
use crate::ui::hits::{RowId, Target};
use crate::ui::screens::detail::{Detail, Link};
use crate::ui::screens::looks::Looks;
use crate::ui::text::clean;

impl App {
    /// The site of Jira, whose pages may be opened in the browser.
    #[must_use]
    pub fn with_site(self, site: Option<String>) -> Self {
        Self { site, ..self }
    }

    /// Call this after every change and at least once a second.
    pub fn on_tick(&mut self, now: Timestamp) -> Vec<Effect> {
        self.started.get_or_insert(now);
        self.messages.on_tick(now);
        self.scroll_at_edge(now);
        self.tell_new_commits();
        let kept = self.keep_story(now);
        let form = self.go_on_with_form();
        let offered = self.make_offer();
        let moved = self.move_for_agent();
        let asked = self.ask_engine(now);
        let on_screen = self.tell_on_screen();
        let told = self.tell_panes(now);
        let panes = self.keep_panes();
        let post = self.keep_post(now);
        let all = kept.into_iter().chain(post).chain(asked).chain(on_screen);
        let all = all.chain(form).chain(offered).chain(moved);
        all.chain(told).chain(panes).collect()
    }

    /// Call this before the program ends.
    pub fn on_end(&mut self) -> Vec<Effect> {
        self.end_drag();
        let panes = self.keep_panes();
        let post = self.keep_post_now();
        let kept = self.keep_now().into_iter().chain(post);
        kept.chain(panes).collect()
    }

    /// Here and not with the answer of GitHub, since the way to the changes can lead
    /// through any command.
    fn tell_new_commits(&mut self) {
        let mut stories = self.stories_in_view().into_iter();
        if let Some(news) = stories.find_map(Detail::news) {
            self.messages.inform(&news);
        }
    }

    fn ask_engine(&mut self, now: Timestamp) -> Vec<Effect> {
        if self.engine != Engine::Connected {
            return Vec::new();
        }
        let story = self.ask_for_story(now);
        let look = match self.ask_for_form(now) {
            None if !self.has_form() => self.ask_for_look(now),
            look => look,
        };
        story.into_iter().chain(look).collect()
    }

    /// The next one waits for the next tick.
    fn ask_for_story(&mut self, now: Timestamp) -> Option<Effect> {
        let ask = self.last_ask + 1;
        let mut stories = self.stories_in_view().into_iter();
        let reading = stories.find_map(|x| x.reading_mut().filter(|x| x.is_due(now)))?;
        let key = reading.key().clone();
        let known_comments = reading.ask(ask, now);
        self.last_ask = ask;
        Some(Effect::Send(ToEngine::Details {
            ask,
            key,
            known_comments,
        }))
    }

    /// The open one first.
    fn stories_in_view(&mut self) -> Vec<&mut Detail> {
        let visible = self.panes.visible();
        let others = self.panes.stories.iter_mut();
        let others = others.filter(|(pane, _)| visible.contains(pane));
        let others = others.map(|(_, shelved)| &mut shelved.detail);
        self.detail.iter_mut().chain(others).collect()
    }

    /// What the user sees counts, so the screen behind a story waits.
    fn ask_for_look(&mut self, now: Timestamp) -> Option<Effect> {
        let ask = self.last_ask + 1;
        let visible = self.panes.visible();
        let snapshot = self.snapshot.as_ref()?;
        let others = self.panes.stories.iter_mut();
        let others = others.filter(|(pane, _)| visible.contains(pane));
        let others = others.map(|(_, shelved)| &mut shelved.detail);
        let mut stories = self.detail.iter_mut().chain(others).peekable();
        let at = if stories.peek().is_none() {
            let wanted = self.pages[self.open].screen.looks_at(snapshot);
            due(&mut self.looks, wanted, ask, now)
        } else {
            stories.find_map(|detail| {
                let wanted = detail.looks_at(snapshot);
                due(detail.looks_mut(), wanted, ask, now)
            })
        }?;
        self.last_ask = ask;
        Some(Effect::Send(ToEngine::Look { ask, at }))
    }

    /// The question may be from a story or from the screen behind it.
    pub(super) fn on_look(&mut self, ask: u64, answer: Result<Box<Content>, String>) {
        let Some(answer) = self.take_form_look(ask, answer) else {
            return;
        };
        let others = self.panes.stories.values_mut();
        let others = others.map(|shelved| &mut shelved.detail);
        let mut stories = self.detail.iter_mut().chain(others);
        let is_new = match stories.find(|detail| detail.looks().waits_for(ask)) {
            Some(detail) => detail.take_look(ask, answer),
            None => self.looks.answer(ask, answer),
        };
        if is_new {
            self.last_click = None;
        }
    }

    /// Whether something from GitHub that is on the screen couldn't be read.
    pub(super) fn has_failed_look(&self) -> bool {
        let Some(snapshot) = &self.snapshot else {
            return false;
        };
        let has_failed = |detail: &Detail| detail.looks().has_failed(&detail.looks_at(snapshot));
        let visible = self.panes.visible();
        let others = self.panes.stories.iter();
        let others = others.filter(|(pane, _)| visible.contains(pane));
        let others = others.map(|(_, shelved)| &shelved.detail);
        let mut stories = self.detail.iter().chain(others).peekable();
        if stories.peek().is_some() {
            return stories.any(has_failed);
        }
        let page = self.pages.get(self.open);
        page.is_some_and(|page| self.looks.has_failed(&page.screen.looks_at(snapshot)))
    }

    pub(super) fn look_again(&mut self) -> Vec<Effect> {
        self.messages.inform("Reading GitHub again.");
        self.sync()
    }

    /// The engine tries a login anew that didn't work, so what failed is read
    /// again at once.
    pub(super) fn sync(&mut self) -> Vec<Effect> {
        self.looks.retry();
        let others = self.panes.stories.values_mut();
        let others = others.map(|shelved| &mut shelved.detail);
        for detail in self.detail.iter_mut().chain(others) {
            detail.looks_mut().retry();
        }
        self.dispatch(vec![Effect::Send(ToEngine::Sync)])
    }

    /// Only the story that has asked with this number takes the answer.
    pub(super) fn on_details(
        &mut self,
        ask: u64,
        key: &StoryKey,
        answer: Result<Box<StoryDetails>, Unread>,
    ) {
        let others = self.panes.stories.values_mut();
        let others = others.map(|shelved| &mut shelved.detail);
        let mut stories = self.detail.iter_mut().chain(others);
        let waits = |x: &&mut Detail| x.reading().is_some_and(|x| x.waits_for(ask));
        if stories
            .find(waits)
            .is_some_and(|detail| detail.read(ask, key, answer))
        {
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
        let detail = self.detail.as_ref();
        let pr = detail.zip(self.snapshot.as_ref());
        if let Some((pr, has_changes)) = pr.and_then(|(detail, s)| detail.page(s)) {
            let (number, page) = (pr.id.number, browser::page_of_pr(pr, has_changes));
            return self.open_pull_request(number, page);
        }
        let Some(reading) = detail.and_then(|detail| detail.reading()) else {
            let text = "Only stories and pull requests can be opened so far.";
            self.messages.inform(text);
            return Vec::new();
        };
        let key = reading.key().clone();
        let url = reading.details().map(|details| details.url.clone());
        self.browse(&clean(&key.0), |site| match &url {
            Some(url) => browser::address(url, site),
            None => browser::page_of(&key, site),
        })
    }

    /// Opens the page of this story, if it is on the user's site.
    pub(super) fn browse(
        &mut self,
        key: &str,
        page: impl FnOnce(&str) -> Option<String>,
    ) -> Vec<Effect> {
        let Some(site) = self.jira_site().map(String::from) else {
            self.say_no_site();
            return Vec::new();
        };
        let Some(page) = page(&site) else {
            let text = format!("The page of {key} isn't on {site}, so it wasn't opened.");
            self.messages.fail(&text);
            return Vec::new();
        };
        self.messages
            .inform(&format!("Opening {key} in the browser."));
        vec![Effect::Browse(page)]
    }

    fn open_pull_request(&mut self, number: u32, page: Option<String>) -> Vec<Effect> {
        if self.demo {
            let text = "The pull requests of the demo have no page.";
            self.messages.inform(text);
            return Vec::new();
        }
        let Some(page) = page else {
            let text = format!("The page of #{number} isn't on GitHub, so it wasn't opened.");
            self.messages.fail(&text);
            return Vec::new();
        };
        let text = format!("Opening #{number} in the browser.");
        self.messages.inform(&text);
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

/// Notes the question if it is time for one.
fn due(looks: &mut Looks, wanted: Vec<Subject>, ask: u64, now: Timestamp) -> Option<Subject> {
    let at = looks.due(wanted, now)?;
    looks.ask(ask, at.clone(), now);
    Some(at)
}
