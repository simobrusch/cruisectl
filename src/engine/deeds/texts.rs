//! What the user wrote for GitHub. It is on disk from the yes until it is surely
//! sent, so that no text gets lost.

use jiff::Timestamp;
use uuid::Uuid;

use super::Order;
use crate::domain::{DeedId, KeptText};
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
    pub fn load_texts(&mut self, found: Result<story_draft::Texts, String>) {
        match found {
            Ok(found) => {
                let unreadable = found.unreadable.iter().map(ToString::to_string);
                self.trouble.add(Source::Texts, unreadable);
                self.texts.0 = found.texts;
            }
            Err(why) => self.trouble.add(Source::Texts, [why]),
        }
    }

    /// Those that the user can go on with: not what is on its way, or what GitHub
    /// has.
    pub fn shown_texts(&self) -> Vec<KeptText> {
        let is_shown = |text: &&KeptText| {
            let id = id_of(text);
            let known = self.known.get(&id).map(|deed| deed.state);
            !self.deeds.has(&id) && known != Some(DeedState::Taken)
        };
        self.texts.0.iter().filter(is_shown).cloned().collect()
    }
}

impl Engine {
    /// Drops the texts that GitHub has, going by what is known of their deeds. The
    /// engine can end before it does that itself.
    pub async fn drop_sent_texts(&self) {
        let sent: Vec<Uuid> = {
            let state = self.lock();
            let is_sent = |text: &&KeptText| {
                let deed = state.known.get(&id_of(text));
                deed.is_some_and(|deed| deed.state == DeedState::Made && deed.state_at >= text.at)
            };
            state
                .texts
                .0
                .iter()
                .filter(is_sent)
                .map(|text| text.id)
                .collect()
        };
        for id in sent {
            self.drop_text(Some(id)).await;
        }
    }

    /// If the disk doesn't take it, the deed goes on all the same: the window still
    /// has the text.
    pub(super) async fn keep_text(&self, order: &Order) {
        let Some(id) = order.errand.text.filter(|_| order.errand.deed.has_text()) else {
            return;
        };
        let text = KeptText {
            id,
            me: order.me.clone(),
            deed: order.errand.deed.clone(),
            at: Timestamp::now(),
        };
        {
            let mut state = self.lock();
            state.texts.0.retain(|known| known.id != id);
            state.texts.0.insert(0, text.clone());
        }
        self.write_text(move |store| store.keep_text(&text)).await;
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

    /// The deed was found on GitHub, so nobody needs its text any more.
    pub(super) async fn drop_text_of(&self, deed: &DeedId) {
        let ids: Vec<Uuid> = {
            let state = self.lock();
            let its = state.texts.0.iter().filter(|text| id_of(text) == *deed);
            its.map(|text| text.id).collect()
        };
        for id in ids {
            self.drop_text(Some(id)).await;
        }
    }

    async fn write_text(
        &self,
        write: impl FnOnce(&DraftStore) -> Result<(), DraftError> + Send + 'static,
    ) {
        let Some(desk) = self.desk() else {
            return;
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
        }
    }
}
