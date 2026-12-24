//! Suggestions that the user doesn't want to see again. They stay on this
//! computer, apart from what the AI gets with the next question.

use std::fs;
use std::path::Path;

use serde::{Deserialize, Serialize};

use super::{Account, AiDesk};
use crate::engine::create::desk::on_disk;
use crate::files;

/// The oldest ones go first.
const MOST: usize = 500;
const LONGEST: usize = 255;

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Rejected {
    account: Account,
    project: String,
    title: String,
}

impl AiDesk {
    /// The newest last. What can't be read is only suggested again.
    pub(super) async fn rejected(&self, account: &Account, project: &str) -> Vec<String> {
        let file = self.rejected.clone();
        let all = on_disk(move || read(&file)).await.unwrap_or_default();
        let is_here = |one: &Rejected| one.account == *account && one.project == project;
        let here = all.into_iter().filter(is_here);
        here.map(|one| one.title).collect()
    }

    /// The caller holds [`AiDesk::files`].
    pub(super) async fn reject(
        &self,
        account: &Account,
        project: &str,
        title: &str,
        is_unwanted: bool,
    ) -> Result<(), String> {
        let file = self.rejected.clone();
        let one = Rejected {
            account: account.clone(),
            project: project.into(),
            title: title.chars().take(LONGEST).collect(),
        };
        let saved = on_disk(move || {
            let mut all = read(&file);
            all.retain(|other| *other != one);
            all.extend(is_unwanted.then_some(one));
            let old = all.len().saturating_sub(MOST);
            files::replace(&file, serde_json::to_vec_pretty(&all[old..])?)
        });
        saved.await?.map_err(|error| {
            let effect = if is_unwanted {
                "it may be suggested again"
            } else {
                "it won't be suggested again"
            };
            format!("Could not remember that ({error}), so {effect}.")
        })
    }
}

fn read(file: &Path) -> Vec<Rejected> {
    let bytes = fs::read(file).unwrap_or_default();
    serde_json::from_slice(&bytes).unwrap_or_default()
}
