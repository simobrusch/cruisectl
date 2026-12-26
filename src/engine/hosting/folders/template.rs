//! The template for pull requests, as the main branch has it.

use super::failure::failed;
use crate::domain::pr_text::{TemplateAt, find_template};
use crate::engine::works::{Failure, RepoTemplate};
use crate::git::{Commit, GitError, Store};

pub(super) async fn read(
    store: &Store,
    main: &Commit,
    wanted: Option<&str>,
) -> Result<RepoTemplate, Failure> {
    let paths = store.paths_at(main).await.map_err(failed)?;
    let paths: Vec<&str> = paths.iter().map(String::as_str).collect();
    let path = match find_template(&paths, wanted) {
        TemplateAt::Path(path) => path,
        TemplateAt::None => return Ok(RepoTemplate::None),
        TemplateAt::Several => return Ok(RepoTemplate::Several),
        TemplateAt::Lost => return Ok(RepoTemplate::Unread),
    };
    match store.file_at(main, path).await {
        Ok(Some(text)) => Ok(RepoTemplate::Text(text)),
        // It was in the list, so its name isn't what it seems.
        Ok(None) | Err(GitError::File { .. }) => Ok(RepoTemplate::Unread),
        Err(error) => Err(failed(error)),
    }
}
