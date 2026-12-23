//! Reviews that the user has not sent yet, one for each pull request.

use super::{Loaded, Store, StoreError};
use crate::domain::{PrId, ReviewDraft};

impl Store {
    pub fn save_draft(&mut self, draft: &ReviewDraft) -> Result<(), StoreError> {
        let json = serde_json::to_string(draft)?;
        let sql = "INSERT INTO review_drafts (repo, number, json) VALUES (?1, ?2, ?3)
            ON CONFLICT (repo, number) DO UPDATE SET json = ?3";
        let PrId { repo, number } = &draft.pr;
        self.conn.execute(sql, (repo, number, json))?;
        Ok(())
    }

    /// Only after it was sent, or if the user throws it away.
    pub fn delete_draft(&mut self, pr: &PrId) -> Result<(), StoreError> {
        let sql = "DELETE FROM review_drafts WHERE repo = ?1 AND number = ?2";
        self.conn.execute(sql, (&pr.repo, pr.number))?;
        Ok(())
    }

    pub fn drafts(&self) -> Result<Loaded<ReviewDraft>, StoreError> {
        let sql = "SELECT json FROM review_drafts ORDER BY repo, number";
        let mut query = self.conn.prepare(sql)?;
        Loaded::from_rows(query.query([])?, ["review draft", "review drafts"])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::samples::{pr_id, review_draft};
    use crate::store::tests::temp_store;

    #[test]
    fn a_draft_stays_until_it_is_deleted() {
        let (_dir, mut store) = temp_store();
        let other = ReviewDraft {
            pr: PrId {
                number: 99,
                ..pr_id()
            },
            ..review_draft()
        };
        let changed = ReviewDraft {
            body: "One more thing.".into(),
            ..review_draft()
        };
        for draft in [&review_draft(), &other, &changed] {
            store.save_draft(draft).expect("save");
        }

        let drafts = store.drafts().expect("load").items;
        assert_eq!(drafts, [changed, other.clone()]);

        store.delete_draft(&pr_id()).expect("delete");
        assert_eq!(store.drafts().expect("load").items, [other]);
    }
}
