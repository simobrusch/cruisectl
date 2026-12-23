//! Packs the store anew once it has too many files. Each fetch adds some, and
//! every command in every clone looks through all of them.

use std::fs;
use std::path::Path;
use std::sync::Arc;

use super::error::GitError;
use super::files::on_disk;
use super::lock::Lock;
use super::store::Store;

/// As many as Git itself allows before it cleans up.
#[derive(Clone, Copy, Debug)]
pub(super) struct Most {
    pub packs: usize,
    /// Objects in files of their own, in one of their 256 folders.
    pub loose: usize,
}

impl Default for Most {
    fn default() -> Self {
        Self {
            packs: 50,
            loose: 27,
        }
    }
}

impl Store {
    /// Tells whether it did something. Everyone else can go on, also with a
    /// fetch: Git first adds the new pack, then deletes only what it has put in
    /// there, and looks again if a pack is gone. No object is lost, not even one
    /// that no branch at the remote has any more: a clone could need it.
    pub(super) async fn repack(&self, most: Most) -> Result<bool, GitError> {
        let objects = self.objects();
        let is_full = on_disk(move || {
            let packs = count(&objects.join("pack"), "pack");
            Ok(packs > most.packs || count(&objects.join("17"), "") > most.loose)
        });
        if !is_full.await? {
            return Ok(false);
        }
        // Two of these at once would only do the same work.
        let Some(lock) = Lock::try_take(&self.beside(".packing"))? else {
            return Ok(false);
        };
        let words = [
            "repack",
            "-a",
            "-d",
            "--keep-unreachable",
            "--no-write-bitmap-index",
            "-q",
        ];
        let call = self.call(words).long().keep(&Arc::new(lock));
        self.git.ask(&call).await?;
        Ok(true)
    }
}

fn count(folder: &Path, extension: &str) -> usize {
    let names = fs::read_dir(folder).into_iter().flatten().flatten();
    let names = names.filter(|entry| {
        let path = entry.path();
        path.extension().unwrap_or_default() == extension
    });
    names.count()
}
