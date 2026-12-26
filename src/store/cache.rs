//! The last known data, one JSON row per item.

use jiff::Timestamp;
use rusqlite::{Connection, ErrorCode, OptionalExtension, Rows, types::ValueRef};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use super::{Store, StoreError};
use crate::domain::{
    BoardKind, Column, JiraAccount, Person, Pr, Repo, Run, Session, Sprint, Story,
};

/// A type that can be saved in the cache.
///
/// If old rows can no longer be read as the changed type, a migration must
/// empty the cache. It is only a copy, so the next sync fills it again.
pub trait Cached: Serialize + DeserializeOwned {
    /// The name of this type in the database.
    const KIND: &'static str;
    /// What one item and several are called in problem texts.
    const NAMES: [&'static str; 2];

    /// Unique among all items of the same kind.
    fn cache_id(&self) -> String;
}

macro_rules! cached {
    ($type:ty, $kind:literal, $id:ident, $names:expr) => {
        impl Cached for $type {
            const KIND: &'static str = $kind;
            const NAMES: [&'static str; 2] = $names;

            fn cache_id(&self) -> String {
                self.$id.to_string()
            }
        }
    };
}

cached!(Story, "story", id, ["saved story", "saved stories"]);
cached!(Repo, "repo", id, ["saved repo", "saved repos"]);
// The user, whom Jira knows by another ID.
cached!(
    Person,
    "github_me",
    id,
    ["saved GitHub account", "saved GitHub accounts"]
);
cached!(Pr, "pr", id, ["saved pull request", "saved pull requests"]);
cached!(
    Run,
    "run",
    id,
    ["saved pipeline run", "saved pipeline runs"]
);
cached!(
    Session,
    "session",
    id,
    ["saved agent session", "saved agent sessions"]
);
cached!(Sprint, "sprint", id, ["saved sprint", "saved sprints"]);

/// The rows that could be read, and at most one line about those that could not.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Loaded<T> {
    pub items: Vec<T>,
    pub problems: Vec<String>,
}

impl<T: DeserializeOwned> Loaded<T> {
    /// Reads the first column of all rows as JSON. Rows that cannot be read are
    /// skipped and counted; the problem text never repeats their content.
    pub(super) fn from_rows(rows: Rows<'_>, names: [&str; 2]) -> Result<Self, StoreError> {
        let mut items = Vec::new();
        let problems = read_rows(rows, names, |item| {
            items.push(item);
            true
        })?;
        Ok(Self { items, problems })
    }
}

/// Hands over the rows until `take` returns that it needs no more. Returns at
/// most one line about those that could not be read.
pub(super) fn read_rows<T: DeserializeOwned>(
    mut rows: Rows<'_>,
    [one, many]: [&str; 2],
    mut take: impl FnMut(T) -> bool,
) -> Result<Vec<String>, StoreError> {
    let mut skipped = 0;
    while let Some(row) = rows.next()? {
        match parse(row.get_ref(0)?) {
            Some(item) => {
                if !take(item) {
                    break;
                }
            }
            None => skipped += 1,
        }
    }
    Ok(problems(skipped, [one, many]))
}

/// At most one line about the rows that could not be read.
pub(super) fn problems(skipped: usize, [one, many]: [&str; 2]) -> Vec<String> {
    let problem = match skipped {
        0 => None,
        1 => Some(format!("Could not read 1 {one}, so it was skipped.")),
        _ => Some(format!(
            "Could not read {skipped} {many}, so they were skipped."
        )),
    };
    problem.into_iter().collect()
}

/// `None` if the value is not text or does not hold a `T`.
pub(super) fn parse<T: DeserializeOwned>(json: ValueRef<'_>) -> Option<T> {
    serde_json::from_str(json.as_str().ok()?).ok()
}

/// The only constraint an insert can break is the unique ID.
fn insert_error<T: Cached>(error: rusqlite::Error, id: String) -> StoreError {
    match error.sqlite_error_code() {
        Some(ErrorCode::ConstraintViolation) => StoreError::Duplicate { kind: T::KIND, id },
        _ => error.into(),
    }
}

/// What the UI needs besides the items to show the board after a start.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Meta {
    /// Board columns from left to right.
    pub columns: Vec<Column>,
    pub me: Person,
    /// Missing in rows of older versions.
    #[serde(default)]
    pub board: BoardKind,
    pub synced_at: Option<Timestamp>,
    /// Whose data this is.
    pub account: Option<JiraAccount>,
}

pub(super) const META_KIND: &str = "meta";
/// The account again, in a row that upgrades keep.
pub(super) const ACCOUNT_KIND: &str = "account";
const META_ID: &str = "board";
const INSERT: &str = "INSERT INTO cache (kind, id, json) VALUES (?1, ?2, ?3)";

fn replace<T: Cached>(conn: &Connection, items: &[T]) -> Result<(), StoreError> {
    conn.execute("DELETE FROM cache WHERE kind = ?1", [T::KIND])?;
    let mut insert = conn.prepare(INSERT)?;
    for item in items {
        let json = serde_json::to_string(item)?;
        let id = item.cache_id();
        if let Err(error) = insert.execute([T::KIND, &id, &json]) {
            return Err(insert_error::<T>(error, id));
        }
    }
    Ok(())
}

fn save_meta(conn: &Connection, meta: &Meta) -> Result<(), StoreError> {
    let json = serde_json::to_string(meta)?;
    let sql = format!("{INSERT} ON CONFLICT (kind, id) DO UPDATE SET json = ?3");
    conn.execute(&sql, [META_KIND, META_ID, &json])?;
    match &meta.account {
        Some(account) => {
            let json = serde_json::to_string(account)?;
            conn.execute(&sql, [ACCOUNT_KIND, META_ID, &json])?;
        }
        None => {
            conn.execute("DELETE FROM cache WHERE kind = ?1", [ACCOUNT_KIND])?;
        }
    }
    Ok(())
}

impl Store {
    /// Replaces all items of this kind. On an error nothing changes.
    pub fn replace<T: Cached>(&mut self, items: &[T]) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        replace(&tx, items)?;
        Ok(tx.commit()?)
    }

    /// Replaces the whole board. On an error nothing changes, so stories never
    /// stand beside the account of others.
    pub fn save_board(
        &mut self,
        meta: &Meta,
        sprints: &[Sprint],
        stories: &[Story],
    ) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        replace(&tx, sprints)?;
        replace(&tx, stories)?;
        save_meta(&tx, meta)?;
        tx.commit()?;
        self.wipe_rest()
    }

    /// Loads all items of this kind in the order they were saved.
    pub fn load<T: Cached>(&self) -> Result<Loaded<T>, StoreError> {
        let sql = "SELECT json FROM cache WHERE kind = ?1 ORDER BY rowid";
        let mut query = self.conn.prepare(sql)?;
        Loaded::from_rows(query.query([T::KIND])?, T::NAMES)
    }

    pub fn save_meta(&mut self, meta: &Meta) -> Result<(), StoreError> {
        let tx = self.conn.transaction()?;
        save_meta(&tx, meta)?;
        Ok(tx.commit()?)
    }

    /// Whose data this is. Known even if an upgrade has just emptied the rest.
    pub fn load_account(&self) -> Result<Option<JiraAccount>, StoreError> {
        let sql = "SELECT json FROM cache WHERE kind = ?1";
        let account = self
            .conn
            .query_row(sql, [ACCOUNT_KIND], |row| Ok(parse(row.get_ref(0)?)))
            .optional()?;
        // One that cannot be read is nobody's, so the board goes.
        Ok(account.flatten())
    }

    /// `None` until the first save.
    pub fn load_meta(&self) -> Result<Option<Meta>, StoreError> {
        let sql = "SELECT json FROM cache WHERE kind = ?1 AND id = ?2";
        let meta = self
            .conn
            .query_row(sql, [META_KIND, META_ID], |row| {
                Ok(parse::<Meta>(row.get_ref(0)?))
            })
            .optional()?;
        meta.map(|meta| meta.ok_or(StoreError::DamagedMeta))
            .transpose()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::store::tests::{meta, story, temp_store};

    fn keys(stories: &[Story]) -> Vec<&str> {
        stories.iter().map(|s| s.key.0.as_str()).collect()
    }

    #[test]
    fn replace_removes_missing_items() {
        let (_dir, mut store) = temp_store();
        store
            .replace(&[story("PAY-1"), story("PAY-2")])
            .expect("save");

        store
            .replace(&[story("PAY-3"), story("PAY-2")])
            .expect("replace");

        let loaded = store.load::<Story>().expect("load");
        assert_eq!(keys(&loaded.items), ["PAY-3", "PAY-2"]);
    }

    #[test]
    fn replace_leaves_other_kinds_alone() {
        let (_dir, mut store) = temp_store();
        store.replace(&[story("PAY-1")]).expect("save");
        store.save_meta(&meta()).expect("save meta");

        store.replace::<Sprint>(&[]).expect("replace sprints");

        assert_eq!(store.load::<Story>().expect("load").items.len(), 1);
        assert_eq!(store.load_meta().expect("load meta"), Some(meta()));
    }

    #[test]
    fn replace_keeps_the_old_items_when_one_cannot_be_saved() {
        let (_dir, mut store) = temp_store();
        store.replace(&[story("PAY-1")]).expect("save");

        let result = store.replace(&[story("PAY-2"), story("PAY-2")]);

        assert_eq!(
            result.expect_err("same ID twice").to_string(),
            "Two items of kind story have the ID PAY-2, so nothing was saved. Please report this."
        );
        let loaded = store.load::<Story>().expect("load");
        assert_eq!(keys(&loaded.items), ["PAY-1"]);
    }

    #[test]
    fn damaged_cache_row_is_skipped() {
        let (_dir, mut store) = temp_store();
        store
            .replace(&[story("PAY-1"), story("PAY-2"), story("PAY-3")])
            .expect("save");
        store
            .conn
            .execute_batch(
                "UPDATE cache SET json = 'private words' WHERE id = 'PAY-1';
                 UPDATE cache SET json = x'00' WHERE id = 'PAY-3';",
            )
            .expect("damage rows");

        let loaded = store.load::<Story>().expect("load");

        assert_eq!(keys(&loaded.items), ["PAY-2"]);
        assert_eq!(
            loaded.problems,
            ["Could not read 2 saved stories, so they were skipped."]
        );
    }

    #[test]
    fn meta_is_missing_until_saved_and_the_last_save_wins() {
        let (_dir, mut store) = temp_store();
        assert_eq!(store.load_meta().expect("load"), None);

        store.save_meta(&meta()).expect("save");
        let newer = Meta {
            synced_at: None,
            ..meta()
        };
        store.save_meta(&newer).expect("save again");

        assert_eq!(store.load_meta().expect("load"), Some(newer));
    }

    #[test]
    fn damaged_meta_is_an_error() {
        let (_dir, mut store) = temp_store();
        store.save_meta(&meta()).expect("save");
        for damage in ["'{}'", "x'00'"] {
            let sql = format!("UPDATE cache SET json = {damage}");
            store.conn.execute(&sql, []).expect("damage");

            let error = store.load_meta().expect_err(damage);

            assert!(
                matches!(error, StoreError::DamagedMeta),
                "{damage}: {error}"
            );
        }
    }
}
