//! What the user wrote for GitHub. It is on disk from the yes until it is surely
//! sent, so that no text gets lost.

use jiff::Timestamp;
use uuid::Uuid;

use super::Order;
use crate::domain::{Deed, DeedId, KeptText, TextRef};
use crate::engine::Engine;
use crate::engine::create::on_disk;
use crate::engine::state::State;
use crate::engine::trouble::Source;
use crate::store::DeedState;
use crate::story_draft::{self, DraftError, DraftStore};

/// Newest first.
#[derive(Default)]
pub struct Texts(pub Vec<KeptText>);

fn id_of(text: &KeptText) -> DeedId {
    DeedId::of(text.me.as_deref(), &text.deed)
}

impl State {
    /// Takes those from before.
    /// The engine can have ended before the notes in them left the draft of the review.
    pub fn load_texts(&mut self, found: Result<story_draft::Texts, String>) {
        match found {
            Ok(found) => {
                let unreadable = found.unreadable.iter().map(ToString::to_string);
                self.trouble.add(Source::Texts, unreadable);
                self.texts.0 = found.texts;
            }
            Err(why) => self.trouble.add(Source::Texts, [why]),
        }
        for text in self.texts.0.clone() {
            if let Deed::Review { pr, .. } = &text.deed {
                self.drop_lost_notes(pr, &text.notes);
            }
        }
    }

    /// Those that the user can go on with: not what is on its way, or what GitHub
    /// has. No window needs to know which notes are in them.
    pub fn shown_texts(&self) -> Vec<KeptText> {
        let is_shown = |text: &&KeptText| {
            let id = id_of(text);
            let known = self.known.get(&id).map(|deed| deed.state);
            !self.deeds.has(&id) && known != Some(DeedState::Taken) && !self.was_sent(text)
        };
        let shown = self.texts.0.iter().filter(is_shown).cloned();
        let without_notes = |text| KeptText {
            notes: Vec::new(),
            ..text
        };
        shown.map(without_notes).collect()
    }

    /// Whether GitHub has it. The same text can have been written again since.
    fn was_sent(&self, text: &KeptText) -> bool {
        let deed = self.known.get(&id_of(text));
        deed.is_some_and(|deed| deed.state == DeedState::Made && deed.state_at >= text.at)
    }

    /// Those of them that a window may take away. What is on its way isn't, because
    /// it's needed if that fails.
    fn idle_texts(&self, ids: &[Uuid]) -> Vec<Uuid> {
        let texts = self.texts.0.iter();
        let idle = texts.filter(|text| ids.contains(&text.id) && !self.deeds.has(&id_of(text)));
        idle.map(|text| text.id).collect()
    }
}

impl Engine {
    /// Drops the texts that GitHub has, going by what is known of their deeds. The
    /// engine can end before it does that itself.
    pub async fn drop_sent_texts(&self) {
        self.drop_sent(|_| true).await;
    }

    async fn drop_sent(&self, is_one: impl Fn(&KeptText) -> bool) {
        let ids: Vec<Uuid> = {
            let state = self.lock();
            let texts = state.texts.0.iter();
            let sent = texts.filter(|text| is_one(text) && state.was_sent(text));
            sent.map(|text| text.id).collect()
        };
        for id in ids {
            self.drop_text(Some(id)).await;
        }
    }

    /// If the disk doesn't take it, the deed goes on all the same: the window still
    /// has the text. Returns under which ID it is.
    pub(super) async fn keep_text(&self, order: &Order) -> Option<Uuid> {
        let name = order.errand.text.as_ref()?;
        let deed = &order.errand.deed;
        if !deed.has_text() {
            return None;
        }
        Some(self.remember(name, order.me.clone(), deed.clone()).await)
    }

    /// The user goes on with it later.
    pub(super) async fn keep_for_later(&self, name: &TextRef, me: Option<String>, deed: Deed) {
        self.remember(name, me, deed).await;
        let mut state = self.lock();
        if !state.stop.is_on {
            self.publish_news(&mut state);
        }
    }

    /// Another text never loses its place to this one, whatever the window calls it.
    async fn remember(&self, name: &TextRef, me: Option<String>, deed: Deed) -> Uuid {
        let pr = match &deed {
            Deed::Review { pr, .. } => Some(pr.clone()),
            _ => None,
        };
        let (text, old) = {
            let mut state = self.lock();
            let mut texts = state.texts.0.iter();
            let is_other = texts.any(|text| text.id == name.id && text.deed != deed);
            let id = if is_other { Uuid::new_v4() } else { name.id };
            // It would seem to be sent already if it was older than that.
            let its = DeedId::of(me.as_deref(), &deed);
            let at = state.known.time_after(&its, Timestamp::now());
            let notes = name.notes.clone();
            let text = KeptText {
                id,
                me,
                deed,
                notes,
                at,
            };
            let mut old = state.idle_texts(&name.instead);
            old.retain(|old| *old != id);
            let texts = &mut state.texts.0;
            texts.retain(|known| known.id != id && !old.contains(&known.id));
            texts.insert(0, text.clone());
            (text, old)
        };
        let id = text.id;
        let writing = self.write_text(move |store| {
            store.keep_text(&text)?;
            old.into_iter().try_for_each(|old| store.drop_text(old))
        });
        // Until then, only the draft of the review has these words for sure.
        if writing.await
            && let Some(pr) = pr
        {
            self.lock().drop_lost_notes(&pr, &name.notes);
        }
        id
    }

    /// The user doesn't want it any more.
    pub(super) async fn throw_away(&self, name: &TextRef) {
        let ids = [&[name.id], &name.instead[..]].concat();
        let ids = self.lock().idle_texts(&ids);
        for id in ids {
            self.drop_text(Some(id)).await;
        }
    }

    pub(super) async fn drop_text(&self, id: Option<Uuid>) {
        let Some(id) = id else {
            return;
        };
        {
            let mut state = self.lock();
            state.texts.0.retain(|known| known.id != id);
            if !state.stop.is_on {
                self.publish_news(&mut state);
            }
        }
        self.write_text(move |store| store.drop_text(id)).await;
    }

    /// The deed was found on GitHub, so nobody needs its text any more. One that was
    /// written again since stays.
    pub(super) async fn drop_text_of(&self, deed: &DeedId) {
        self.drop_sent(|text| id_of(text) == *deed).await;
    }

    /// Whether the disk has taken it.
    async fn write_text(
        &self,
        write: impl FnOnce(&DraftStore) -> Result<(), DraftError> + Send + 'static,
    ) -> bool {
        let Some(desk) = self.desk() else {
            return false;
        };
        let store = desk.store.clone();
        let written = on_disk(move || write(&store).map_err(|error| error.to_string())).await;
        let mut state = self.lock();
        state.trouble.clear(Source::Texts);
        if let Err(why) = written.and_then(|written| written) {
            state.trouble.add(Source::Texts, [why]);
            if !state.stop.is_on {
                self.publish_news(&mut state);
            }
            return false;
        }
        true
    }
}
