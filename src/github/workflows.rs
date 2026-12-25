//! The workflows that can be started by hand, and what they ask for.

use serde::Deserialize;
use serde_json::json;

use super::error::{Failed, unreadable};
use super::found::{Found, Missing};
use super::log_text::tidy;
use super::reader::Reader;
use super::workflow_file::{self, BadWorkflow};
use crate::domain::{Input, Inputs, Workflow, Workflows};
use crate::http::aside::aside;

/// Of a repo. Nobody finds one among more than these.
const MOST: usize = 300;
/// Whatever is elsewhere, such as Dependabot, is started by GitHub alone.
const FOLDER: &str = ".github/workflows/";

/// All files at once, because no list says which workflows can be started by hand.
const FILES: &str = "query WorkflowFiles($owner: String!, $name: String!) {
  repository(owner: $owner, name: $name) {
    object(expression: \"HEAD:.github/workflows\") {
      ...on Tree { entries { path object { ...on Blob { text isTruncated } } } }
    }
  }
}";

/// GitHub only starts a workflow whose file is on the default branch too.
const FILE: &str =
    "query WorkflowFile($owner: String!, $name: String!, $ref: String!, $path: String!) {
  repository(owner: $owner, name: $name) {
    defaultBranchRef { name target { ...on Commit { file(path: $path) { path } } } }
    ref(qualifiedName: $ref) { target { ...File ...on Tag { target { ...File } } } }
  }
}
fragment File on Commit { file(path: $path) { object { ...on Blob { text isTruncated } } } }";

#[derive(Deserialize)]
struct Listed {
    id: u64,
    name: String,
    path: String,
    state: String,
}

impl Listed {
    fn file(&self) -> String {
        let file = self.path.rsplit('/').next().unwrap_or(&self.path);
        tidy(file)
    }

    /// The name that it gives itself, or else that of its file.
    fn name(&self) -> String {
        if self.name.trim().is_empty() || self.name == self.path {
            return self.file();
        }
        tidy(&self.name)
    }
}

#[derive(Deserialize)]
struct Answer<R> {
    repository: R,
}

#[derive(Deserialize)]
struct WithFolder {
    /// `None` if the default branch has no such folder.
    object: Option<Folder>,
}

#[derive(Deserialize)]
struct Folder {
    entries: Vec<Entry>,
}

#[derive(Deserialize)]
struct Entry {
    path: Option<String>,
    object: Option<Blob>,
}

#[derive(Default, Deserialize)]
#[serde(default, rename_all = "camelCase")]
struct Blob {
    text: Option<String>,
    is_truncated: bool,
}

impl Blob {
    fn whole(self) -> Option<String> {
        self.text.filter(|_| !self.is_truncated)
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct WithFile {
    default_branch_ref: Option<Default>,
    r#ref: Option<Ref>,
}

#[derive(Deserialize)]
struct Default {
    name: String,
    target: Option<Target>,
}

#[derive(Deserialize)]
struct Ref {
    target: Option<Target>,
}

#[derive(Deserialize)]
struct Target {
    file: Option<File>,
    /// The commit of a tag with a text of its own.
    target: Option<Box<Target>>,
}

impl Target {
    fn file(self) -> Option<File> {
        let of_tag = self.target.and_then(|commit| commit.file);
        self.file.or(of_tag)
    }
}

#[derive(Deserialize)]
struct File {
    object: Option<Blob>,
}

/// Leaves out what surely can't be started by hand, going by the files on the
/// default branch. What nobody can tell is there, and [`inputs`] says why it can't
/// be started.
pub(super) async fn list(on: &Reader, repo: &str) -> Result<Workflows, Failed> {
    let (owner, name) = owner_and_name(repo)?;
    let at = ["repos", owner, name, "actions", "workflows"];
    let (listed, missing) = on.pages::<Listed>(&at, &[], MOST).await?.split();
    let asked = json!({"owner": owner, "name": name});
    let answer: Answer<WithFolder> = whole(on.ask(FILES, asked).await?)?;
    let entries = answer.repository.object.map(|folder| folder.entries);
    let not_by_hand = not_by_hand(entries.unwrap_or_default()).await?;
    let is_ours = |listed: &Listed| {
        listed.state != "deleted"
            && listed.path.starts_with(FOLDER)
            && !not_by_hand.contains(&listed.path)
    };
    let workflow = |listed: Listed| Workflow {
        id: listed.id,
        name: listed.name(),
        path: tidy(&listed.path),
    };
    let mut workflows: Vec<_> = listed.into_iter().filter(is_ours).map(workflow).collect();
    workflows.sort_by_cached_key(|workflow| (workflow.name.to_lowercase(), workflow.id));
    Ok(Workflows {
        workflows,
        is_cut: missing.is_some(),
    })
}

/// The paths of those that say themselves that they can't be started by hand.
async fn not_by_hand(entries: Vec<Entry>) -> Result<Vec<String>, Failed> {
    let files = entries.into_iter();
    let files = files.filter_map(|entry| Some((entry.path?, entry.object?.whole()?)));
    let files: Vec<(String, String)> = files.collect();
    let size = files.iter().map(|(_, text)| text.len()).sum();
    let work = move || {
        let not_by_hand = files
            .into_iter()
            .filter(|(_, text)| workflow_file::inputs(text) == Ok(None));
        not_by_hand.map(|(path, _)| path).collect()
    };
    aside(size, work).await.ok_or_else(stopping)
}

/// What the workflow asks for if it is started from this branch or tag.
pub(super) async fn inputs(
    on: &Reader,
    repo: &str,
    workflow: u64,
    branch: &str,
) -> Result<Inputs, Failed> {
    let (owner, name) = owner_and_name(repo)?;
    check_ref(branch)?;
    let id = workflow.to_string();
    let at = ["repos", owner, name, "actions", "workflows", &id];
    let listed = on.get::<Listed>(&at, &[]).await?.into_inner();
    let (Found::Whole(listed) | Found::Part(listed, _)) = &*listed;
    if listed.state.starts_with("disabled") {
        let name = listed.name();
        let why = format!("{name} is turned off on GitHub. Turn it on there first.");
        return Err(Failed::Refused(why));
    }
    let asked = json!({"owner": owner, "name": name, "ref": branch, "path": listed.path});
    let answer: Answer<WithFile> = whole(on.ask(FILE, asked).await?)?;
    let file = listed.file();
    let text = text_of(answer.repository, repo, branch, &file).map_err(Failed::Refused)?;
    let inputs = read(text)
        .await?
        .map_err(|why| Failed::Refused(format!("{file} can't be started from here: {why}.")))?;
    Ok(Inputs { inputs })
}

/// The file on the branch, or why the workflow can't be started from there.
fn text_of(at: WithFile, repo: &str, branch: &str, file: &str) -> Result<String, String> {
    let (repo, branch) = (tidy(repo), tidy(branch));
    // Without a default branch, the repo is empty.
    let default = at.default_branch_ref;
    let default = default.ok_or_else(|| format!("{repo} has no branch yet."))?;
    if default.target.and_then(|commit| commit.file).is_none() {
        let default = tidy(&default.name);
        return Err(format!(
            "{file} isn't on {default}, the default branch, so GitHub can't start it. \
             Merge it there first."
        ));
    }
    let there = at.r#ref;
    let there = there.ok_or_else(|| format!("{repo} has no branch or tag \"{branch}\"."))?;
    let found = there.target.and_then(Target::file);
    let found =
        found.ok_or_else(|| format!("\"{branch}\" doesn't have {file}. Choose another branch."))?;
    let text = found.object.and_then(Blob::whole);
    text.ok_or_else(|| format!("GitHub doesn't show the text of {file}."))
}

async fn read(text: String) -> Result<Result<Option<Vec<Input>>, BadWorkflow>, Failed> {
    let size = text.len();
    let work = move || workflow_file::inputs(&text);
    aside(size, work).await.ok_or_else(stopping)
}

/// An answer that lacks something is none, since what is missing would look like a
/// branch or a file that isn't there.
pub(super) fn whole<T>(found: Found<T>) -> Result<T, Failed> {
    match found.split() {
        (value, None) => Ok(value),
        (_, Some(Missing::Denied(denied))) => {
            let first = denied.into_iter().next();
            Err(first.map_or_else(unreadable, |denied| denied.why))
        }
        (_, Some(Missing::Items)) => Err(Failed::Sso { link: None }),
    }
}

fn stopping() -> Failed {
    Failed::NoAnswer("cruisectl is stopping.".into())
}

pub(super) fn owner_and_name(repo: &str) -> Result<(&str, &str), Failed> {
    let parts = repo.split_once('/');
    parts.ok_or_else(|| Failed::NotSent("This repo has no owner.".into()))
}

pub(super) fn check_ref(name: &str) -> Result<(), Failed> {
    let why = "This isn't the name of a branch or a tag.";
    is_ref(name)
        .then_some(())
        .ok_or_else(|| Failed::NotSent(why.into()))
}

/// Whether this can be the name of a branch or a tag, by the rules of Git. Much of
/// what can't be one stands for some other commit.
fn is_ref(name: &str) -> bool {
    let is_part = |part: &str| {
        let is_file = part.strip_suffix(".lock").is_some() || part.starts_with('.');
        !part.is_empty() && !is_file
    };
    let is_odd = |c: char| c.is_control() || " ~^:?*[\\".contains(c);
    let has_odd = name.contains(is_odd) || name.contains("..") || name.contains("@{");
    let is_flag = name.starts_with('-') || name.ends_with('.') || name == "@";
    !has_odd && !is_flag && name.split('/').all(is_part)
}

#[cfg(test)]
mod tests;
