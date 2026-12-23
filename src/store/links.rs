//! Which story a pull request belongs to, where the user said so.

use serde::{Deserialize, Serialize};

use super::{Loaded, Store, StoreError};
use crate::domain::{PrId, StoryKey};

/// It beats whatever the branch and the title say.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct PrLink {
    pub pr: PrId,
    /// `None` if it belongs to no story. This has to be saved too, or else the
    /// branch would bring the story back.
    pub story: Option<StoryKey>,
}

impl Store {
    pub fn save_link(&mut self, link: &PrLink) -> Result<(), StoreError> {
        let json = serde_json::to_string(link)?;
        let sql = "INSERT INTO pr_links (repo, number, json) VALUES (?1, ?2, ?3)
            ON CONFLICT (repo, number) DO UPDATE SET json = ?3";
        let PrId { repo, number } = &link.pr;
        self.conn.execute(sql, (repo, number, json))?;
        Ok(())
    }

    /// From now on, the branch and the title decide again.
    pub fn forget_link(&mut self, pr: &PrId) -> Result<(), StoreError> {
        let sql = "DELETE FROM pr_links WHERE repo = ?1 AND number = ?2";
        self.conn.execute(sql, (&pr.repo, pr.number))?;
        Ok(())
    }

    pub fn links(&self) -> Result<Loaded<PrLink>, StoreError> {
        let sql = "SELECT json FROM pr_links ORDER BY repo, number";
        let mut query = self.conn.prepare(sql)?;
        Loaded::from_rows(query.query([])?, ["saved link", "saved links"])
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::domain::samples::{key, pr_id};
    use crate::store::tests::temp_store;

    #[test]
    fn a_removed_story_is_remembered_until_the_link_is_forgotten() {
        let (_dir, mut store) = temp_store();
        let link = |story| PrLink { pr: pr_id(), story };
        let links = |store: &Store| store.links().expect("load").items;

        store.save_link(&link(Some(key()))).expect("save");
        assert_eq!(links(&store), [link(Some(key()))]);

        store.save_link(&link(None)).expect("save again");
        assert_eq!(links(&store), [link(None)]);

        store.forget_link(&pr_id()).expect("forget");
        assert_eq!(links(&store), []);
    }
}
