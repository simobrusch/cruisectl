//! What the user answered to remarks, where GitHub has no place for it.

use jiff::Timestamp;
use serde::{Deserialize, Serialize};

use super::{Loaded, Store, StoreError};
use crate::domain::{Answered, PrId, RemarkId};

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct RemarkAnswer {
    pub pr: PrId,
    pub remark: RemarkId,
    pub answer: Answered,
    pub at: Timestamp,
    /// When the text that they saw was changed the last time, `None` if it never was.
    #[serde(default)]
    pub edited: Option<Timestamp>,
}

impl Store {
    /// Takes the place of an older answer to the same remark.
    pub fn save_answer(&mut self, answer: &RemarkAnswer) -> Result<(), StoreError> {
        let json = serde_json::to_string(answer)?;
        let sql = "INSERT INTO remark_answers (repo, number, remark, json)
            VALUES (?1, ?2, ?3, ?4)
            ON CONFLICT (repo, number, remark) DO UPDATE SET json = ?4";
        let PrId { repo, number } = &answer.pr;
        self.conn
            .execute(sql, (repo, number, &answer.remark.0, json))?;
        Ok(())
    }

    pub fn forget_answer(&mut self, pr: &PrId, remark: &RemarkId) -> Result<(), StoreError> {
        let sql = "DELETE FROM remark_answers WHERE repo = ?1 AND number = ?2 AND remark = ?3";
        self.conn.execute(sql, (&pr.repo, pr.number, &remark.0))?;
        Ok(())
    }

    pub fn answers(&self) -> Result<Loaded<RemarkAnswer>, StoreError> {
        let sql = "SELECT json FROM remark_answers ORDER BY repo, number, remark";
        let mut query = self.conn.prepare(sql)?;
        Loaded::from_rows(query.query([])?, ["saved answer", "saved answers"])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::samples::{at, pr_id};
    use crate::store::tests::temp_store;

    #[test]
    fn the_last_answer_to_a_remark_counts() {
        let (_dir, mut store) = temp_store();
        let answer = |remark: &str, answer| RemarkAnswer {
            pr: pr_id(),
            remark: RemarkId(remark.into()),
            answer,
            at: at(5),
            edited: None,
        };
        let rejected = answer("IC_1", Answered::Rejected("We need it.".into()));
        for answer in [
            &answer("IC_1", Answered::Seen),
            &answer("IC_2", Answered::Seen),
            &rejected,
        ] {
            store.save_answer(answer).expect("save");
        }

        let saved = store.answers().expect("load").items;

        assert_eq!(saved, [rejected.clone(), answer("IC_2", Answered::Seen)]);
        let second = RemarkId("IC_2".into());
        store.forget_answer(&pr_id(), &second).expect("forget");
        assert_eq!(store.answers().expect("load").items, [rejected]);
    }
}
