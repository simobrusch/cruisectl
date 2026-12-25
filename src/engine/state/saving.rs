//! What the state saves of the board, and what it says if that fails.

use tokio::time::Instant;

use super::State;
use crate::engine::trouble::Source;
use crate::store::{Copies, Meta, Store, StoreError};

impl State {
    /// Deletes the board on the disk, even if a new one is about to be saved.
    pub fn delete_board(&mut self, copies: Copies) {
        let delete = move |store: &mut Store| store.forget_board(copies);
        self.store
            .save(Source::OldBoard, "that the old board is gone", delete);
    }

    pub fn save_board(&mut self) {
        let meta = self.meta();
        let sprints = self.board.sprints.clone();
        let stories = self.board.stories.clone();
        let save = move |store: &mut Store| store.save_board(&meta, &sprints, &stories);
        self.store.save(Source::SavedBoard, "the board", save);
        self.saved_age = Some((self.synced_at, Instant::now()));
    }

    /// Does nothing if the store has it already. If the store lacks the board, it
    /// gets all of it: with a new age, the old stories there would look new. A
    /// board that could not be read is still there and stays.
    pub fn save_age(&mut self) {
        if self.store.lacks(Source::SavedBoard) {
            self.save_board();
            return;
        }
        if self.saved_age.is_some_and(|(age, _)| age == self.synced_at) {
            return;
        }
        let meta = self.meta();
        let save = move |store: &mut Store| store.save_meta(&meta);
        self.store
            .save(Source::SavedAge, "the age of the board", save);
        self.saved_age = Some((self.synced_at, Instant::now()));
    }

    fn meta(&self) -> Meta {
        Meta {
            columns: self.board.columns.clone(),
            me: self.board.me.clone(),
            board: self.board.board,
            synced_at: self.synced_at,
            account: self.whose.account.clone(),
        }
    }

    /// A failed write loses nothing on the screen, but the user must know.
    pub fn note_saved(&mut self, source: Source, what: &str, saved: Result<(), StoreError>) {
        self.trouble.clear(source);
        if saved.is_ok() && !self.store.lacks(source) {
            match source {
                Source::SavedAnswers => self.unsaved_answers.clear(),
                Source::SavedLinks => self.links.are_saved(),
                Source::SavedDeeds => self.deeds_are_saved(),
                Source::SavedReviews => self.reviews_are_saved(),
                _ => {}
            }
        }
        if source == Source::SavedBoard {
            // It has its age with it, and tries again to clean up.
            self.trouble.clear(Source::SavedAge);
            self.trouble.clear(Source::OldBoard);
        }
        if saved.is_err() && matches!(source, Source::SavedBoard | Source::SavedAge) {
            self.saved_age = None;
        }
        if let Err(error) = saved {
            self.trouble
                .add(source, [format!("Could not save {what}: {error}")]);
        }
    }
}
