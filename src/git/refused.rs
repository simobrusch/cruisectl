//! Why the automatic loop may not go on in a work folder. Nothing was changed
//! then, unless it says so.

use std::path::{Path, PathBuf};

use super::error::GitError;
use super::forget::StillOpen;
use super::markers::MarkedFile;
use super::missing::MissingChange;
use super::repo::Commit;

#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub enum Refused {
    /// Carries the commit that has to be there.
    #[error(
        "The branch was rewritten: the commit {0} is no longer part of it. Put it \
         back, or start the story anew from here."
    )]
    Rewritten(Commit),
    #[error("Not everything in the work folder is committed yet. Commit it first.")]
    OpenChanges,
    #[error(
        "Git doesn't know who you are. Set user.name and user.email with \"git config --global\"."
    )]
    NoName,
    #[error("A commit needs a message.")]
    NoMessage,
    #[error("The files have changed since the tests ran. Let them run again.")]
    NotTested,
    /// Hand in the paths to take these files all the same.
    #[error("Look at these before they are committed: {}.{}", listed(.0.iter().map(|doubt| doubt.path.as_path())), without_filter(.0))]
    Doubts(Vec<Doubt>),
    /// The user can say that these are examples, see [`MarkedFile::as_examples`].
    #[error("There are still marks of a conflict in {}. Solve it first.", listed(.0.iter().map(|file| file.path.as_path())))]
    Markers(Vec<MarkedFile>),
    /// Hand it in if the files are right as they are. The lines are not in the
    /// message, since they are text of the repo.
    #[error(
        "The merge may lack what the main branch changed in {}. Check the missing lines.",
        listed(files_of(.0).into_iter())
    )]
    Dropped(Vec<MissingChange>),
    /// Files that Git doesn't know, or was told not to look at.
    #[error("These files are in the way: {}. Move them elsewhere first.", listed(.0.iter().map(PathBuf::as_path)))]
    InTheWay(Vec<PathBuf>),
    #[error(
        "Commits that were made since the merge began are at the remote already, or \
         may be, so it can't be undone here. Finish it, or forget it if you have sorted \
         it out by hand."
    )]
    Pushed,
    #[error(
        "A merge of the main branch that cruisectl has begun is still open here. \
         Finish it, undo it, or forget it if you have sorted it out by hand."
    )]
    MergeWaits,
    /// Hand it in to forget the merge all the same.
    #[error("The merge of the main branch isn't sorted out yet.{}", open_in(.0))]
    StillOpen(StillOpen),
    #[error("No merge of the main branch is under way here.")]
    NoMerge,
    /// The files are partly those of the main branch.
    #[error("The merge of the main branch was cut off. Undo it, then merge again.")]
    MergeCutOff,
    #[error("This merge needs Git 2.38 or newer. Update Git, or merge the main branch yourself.")]
    GitTooOld,
    /// Nothing was written yet, unless this is in [`Refused::Unfinished`].
    #[error("These files have just changed: {}. Try again when nobody writes to them.", listed(.0.iter().map(PathBuf::as_path)))]
    Touched(Vec<PathBuf>),
    /// An attribute such as `ident` lets Git save them without a part of what is
    /// in them, so nobody can write them anew without losing that part.
    #[error(
        "Git has saved these files in another form: {}. Copy what you need from them, delete \
         them and get them back with \"git checkout -- <file>\". Then merge again.",
        listed(.0.iter().map(PathBuf::as_path))
    )]
    NotAsSaved(Vec<PathBuf>),
    /// Carries what went wrong. All that was there is still in the work folder
    /// or kept.
    #[error(
        "Only a part of the files could be written. {0} Then undo the merge of the main branch."
    )]
    Unfinished(Box<GitError>),
    #[error("{} is bigger than 100 MB. Take it out of the work folder, or let Git ignore it.", listed([.0.as_path()].into_iter()))]
    FileTooBig(PathBuf),
    #[error("The changed files have more than 1 GB together. Let Git ignore some of them.")]
    TooMuch,
}

/// A file that the user should look at before it gets into the branch for good.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Doubt {
    pub path: PathBuf,
    pub why: Doubtful,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Doubtful {
    /// Its size in bytes. It is new and has more than 5 MB.
    Large(u64),
    /// An agent has committed it although Git is told to ignore it, or Git was
    /// told so until the rules changed in this story.
    Ignored,
    /// It looks like a key or a login. Either an agent has committed it, or Git
    /// knew the file before and it had no key then.
    Private,
    /// An attribute lets Git save something else than what is in the file, and
    /// not only other ends of lines. So the tests saw another file.
    Converted,
    /// Its name ends as one that was rescued, see
    /// [`Committed::rescued`](super::Committed::rescued). Nobody may have seen it.
    Rescued {
        /// The file that it was rescued from belongs to a filter, such as Git LFS,
        /// but the rule for that doesn't fit this name. So Git would save the whole
        /// file itself.
        loses_filter: bool,
    },
}

const LONGEST_NAME: usize = 100;

/// The first ones. Names of files come from an agent and can be very long.
fn listed<'a>(paths: impl ExactSizeIterator<Item = &'a Path>) -> String {
    const SHOWN: usize = 3;
    let readable = |path: &Path| {
        let name = path.display().to_string();
        let name = name.chars().filter(|c| !c.is_control());
        name.take(LONGEST_NAME).collect::<String>()
    };
    let more = paths.len().saturating_sub(SHOWN);
    let names: Vec<String> = paths.take(SHOWN).map(readable).collect();
    let end = if more > 0 {
        format!(" and {more} more")
    } else {
        String::new()
    };
    names.join(", ") + &end
}

/// Each only once, in this order.
fn files_of(changes: &[MissingChange]) -> Vec<&Path> {
    let mut files: Vec<&Path> = changes.iter().map(|change| change.path.as_path()).collect();
    files.dedup();
    files
}

fn without_filter(doubts: &[Doubt]) -> String {
    let lost = Doubtful::Rescued { loses_filter: true };
    let files = doubts.iter().filter(|doubt| doubt.why == lost);
    let files: Vec<&Path> = files.map(|doubt| doubt.path.as_path()).collect();
    if files.is_empty() {
        return String::new();
    }
    format!(
        " Git would save these without their filter, since its rule doesn't fit the new name: {}.",
        listed(files.into_iter())
    )
}

fn open_in(open: &StillOpen) -> String {
    let mut marked: Vec<&Path> = open.marks.iter().map(|file| file.path.as_path()).collect();
    marked.dedup();
    let files = files_of(&open.lacking);
    let (marks, lacking) = (
        listed(marked.iter().copied()),
        listed(files.iter().copied()),
    );
    let sentences = [
        (
            format!(" There are marks of a conflict in {marks}."),
            &marked,
        ),
        (
            format!(
                " The branch or the work folder may lack what main has changed in {lacking}. If an \
                 undo was cut off, undo it again."
            ),
            &files,
        ),
    ];
    let sentences = sentences.into_iter().filter(|(_, files)| !files.is_empty());
    sentences.map(|(sentence, _)| sentence).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_a_few_names_are_shown_without_hostile_characters() {
        let names = ["a\u{1b}[31m\n", &"b".repeat(200), "c", "d", "e"];
        let big = Refused::FileTooBig("a\u{1b}[31m\n".into());
        assert!(big.to_string().starts_with("a[31m is bigger"), "{big}");
        let marked = |name: &&str| MarkedFile {
            path: name.into(),
            id: String::new(),
            is_conflict: true,
        };
        let refused = Refused::Markers(names.iter().map(marked).collect());
        let long = "b".repeat(100);
        assert_eq!(
            refused.to_string(),
            format!(
                "There are still marks of a conflict in a[31m, {long}, c and 2 more. Solve it first."
            )
        );
    }
}
