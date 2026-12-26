//! What was sent to GitHub, so that nothing is sent twice by mistake.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{Loaded, Store, StoreError};
use crate::domain::{Deed, DeedId, SentNote};

/// A deed that was sent, or is about to be.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct SavedDeed {
    pub id: DeedId,
    /// The ID of the GitHub login.
    pub me: Option<String>,
    /// How the user knows this login.
    pub name: Option<String>,
    /// The deed without the texts of the user.
    pub deed: Deed,
    /// The notes that went out with a review.
    #[serde(default)]
    pub notes: Vec<SentNote>,
    /// As in the log.
    pub what: String,
    pub target: String,
    /// When it was sent last, by our clock. The log has the same time.
    pub sent_at: Timestamp,
    /// When the first of the tries was sent that can have done what is found, by our
    /// clock. The same as `sent_at` if that is only the last one.
    pub first_sent_at: Timestamp,
    /// When it was sent first, by the clock of GitHub, if anybody knew that.
    pub since: Option<Timestamp>,
    /// What GitHub named when it took the deed.
    pub given: Option<String>,
    /// Whether it named an earlier try with that, and not the last one.
    pub is_given_earlier: bool,
    pub state: DeedState,
    /// Since when it is in this state.
    pub state_at: Timestamp,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum DeedState {
    /// Written before it is sent. If the engine ends now, nobody knows.
    OnItsWay,
    /// Nobody knows whether GitHub made it.
    Unclear,
    /// GitHub has it but isn't done.
    Taken,
    Made,
    /// Surely not made.
    NotMade,
}

impl DeedState {
    /// Whether nobody has to think of it any more.
    pub fn is_settled(self) -> bool {
        matches!(self, Self::Made | Self::NotMade)
    }
}

impl Store {
    pub fn save_deed(&mut self, deed: &SavedDeed) -> Result<(), StoreError> {
        let json = serde_json::to_string(deed)?;
        let sql = "INSERT INTO deeds (id, json) VALUES (?1, ?2)
            ON CONFLICT (id) DO UPDATE SET json = ?2";
        self.conn.execute(sql, (&deed.id.0, json))?;
        Ok(())
    }

    pub fn delete_deed(&mut self, id: &DeedId) -> Result<(), StoreError> {
        let sql = "DELETE FROM deeds WHERE id = ?1";
        self.conn.execute(sql, [&id.0])?;
        Ok(())
    }

    pub fn deeds(&self) -> Result<Loaded<SavedDeed>, StoreError> {
        let mut query = self.conn.prepare("SELECT json FROM deeds ORDER BY id")?;
        Loaded::from_rows(query.query([])?, ["sent change", "sent changes"])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::sample_tests::saved_deeds;
    use crate::store::tests::temp_store;

    #[test]
    fn a_deed_has_one_row_until_it_is_deleted() {
        let (_dir, mut store) = temp_store();
        let first = saved_deeds().remove(0);
        let made = SavedDeed {
            state: DeedState::Made,
            ..first.clone()
        };
        for deed in [&first, &made] {
            store.save_deed(deed).expect("save");
        }
        assert_eq!(store.deeds().expect("load").items, [made]);

        store.delete_deed(&first.id).expect("delete");
        assert_eq!(store.deeds().expect("load").items, []);
    }
}
