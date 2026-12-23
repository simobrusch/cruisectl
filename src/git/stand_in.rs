//! A folder that takes the place of the settings in a Git folder.
//!
//! Git reads settings, hooks and attributes from the shared part of a repo
//! (`GIT_COMMON_DIR`). Ours has links to the branches and objects, but its
//! settings are written by us. So whatever an agent puts into its settings, even
//! while Git runs, is never read. Turning settings off one by one could not do
//! that: many have names that anyone can make up, such as `filter.<name>.clean`.

use std::fs::{self, File};
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::symlink;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use super::call::{Call, Settings};
use super::error::GitError;
use super::files::on_disk;
use super::inside::View;
use super::layout::core;
use super::program::failure;
use super::run::{Output, Talk};
use super::scratch::Temp;
use super::store::Store;
use super::walk::Place;

/// What Git may see of the work folder's Git data. Left out on purpose:
/// `config`, `hooks`, `info/attributes`, `info/grafts`, `modules`, `remotes`,
/// `branches`, `shallow` and `worktrees`.
const LINKS: [&str; 4] = ["info/exclude", "logs", "packed-refs", "refs"];
/// The objects of an agent, but not those of the store.
const ALONE: &str = "alone";

/// Asks Git about the Git folder of a work folder or of an agent.
pub(super) struct StandIn<'a> {
    store: &'a Store,
    data: PathBuf,
    /// Where the files are. The Git folder of an agent has none for us.
    files: Option<PathBuf>,
    temp: Arc<Temp>,
}

impl<'a> StandIn<'a> {
    /// For a work folder. Only its files come from an agent, so Git runs as
    /// usual, with settings of ours: those of the user can name programs that
    /// lie among the files.
    pub async fn of_folder(store: &'a Store, folder: &Path) -> Result<Self, GitError> {
        Self::new(store, folder.join(".git"), Some(folder.to_path_buf())).await
    }

    /// For the Git folder of an agent, in the sandbox.
    pub async fn of_agent(store: &'a Store, data: &Path) -> Result<Self, GitError> {
        Self::new(store, data.to_path_buf(), None).await
    }

    async fn new(
        store: &'a Store,
        data: PathBuf,
        files: Option<PathBuf>,
    ) -> Result<Self, GitError> {
        let temp = Arc::new(store.scratch.folder()?);
        let (place, from) = (temp.path.clone(), data.clone());
        let settings = core(files.is_none(), store.format);
        let ignored = store.git.ignored_by_user();
        let agent_borrows = files.is_none().then(|| store.objects());
        on_disk(move || {
            if agent_borrows.is_some() {
                check_files(&from)?;
            }
            let filled = fill(&place, &from, &settings, &ignored)
                .and_then(|()| fill_objects(&place, &from, agent_borrows.as_deref()));
            filled.map_err(|error| GitError::file(&place, &error))
        })
        .await?;
        Ok(Self {
            store,
            data,
            files,
            temp,
        })
    }

    pub fn call<const N: usize>(&self, words: [&str; N]) -> Call {
        self.adopt(Call::new(Settings::Ours, words))
    }

    /// For words that are put together first.
    pub fn words(&self, words: &[&str]) -> Call {
        self.adopt(Call::new(Settings::Ours, words.iter().copied()))
    }

    /// Lets a call work on this Git folder.
    pub fn adopt(&self, call: Call) -> Call {
        let call = call
            .with("GIT_DIR", &self.data)
            .with("GIT_COMMON_DIR", &self.temp.path)
            .keep(&self.temp);
        match &self.files {
            Some(files) => call.with("GIT_WORK_TREE", files),
            None => call.inside(View {
                folder: self.temp.path.clone(),
                others: vec![self.data.clone(), self.store.objects()],
            }),
        }
    }

    /// Where the objects of this Git folder are.
    pub fn objects(&self) -> PathBuf {
        self.data.join("objects")
    }

    /// Lets a call see only the objects that the agent has itself.
    pub fn without_store(&self, call: Call) -> Call {
        call.with("GIT_OBJECT_DIRECTORY", self.name(ALONE))
    }

    pub async fn ask(&self, call: &Call) -> Result<Vec<u8>, GitError> {
        self.store.git.ask(call).await
    }

    pub async fn answer(&self, call: &Call) -> Result<Output, GitError> {
        self.store.git.answer(call).await
    }

    /// Writes an answer about all files of a repo to a file, since it can be very
    /// long. The caller has to look at the code.
    pub async fn answer_about_files(&self, call: Call) -> Result<(PathBuf, Output), GitError> {
        let (file, output) = self.output(&uuid::Uuid::new_v4().to_string())?;
        let answer = self.answer(&call.wide().output(output)).await?;
        Ok((file, answer))
    }

    /// The same for a call that has to succeed.
    pub async fn ask_about_files(&self, call: Call) -> Result<PathBuf, GitError> {
        let (file, answer) = self.answer_about_files(call).await?;
        if answer.code == Some(0) {
            return Ok(file);
        }
        Err(failure(&answer))
    }

    /// Starts a command that answers as long as it is asked.
    pub fn talk<const N: usize>(&self, words: [&str; N]) -> Result<Talk, GitError> {
        self.store.git.talk(&self.call(words))
    }

    /// How long a command may take that isn't quick.
    pub fn patience(&self) -> Duration {
        self.store.git.times.long
    }

    /// Lines for Git that leave out everything the remote has.
    pub async fn without_known(&self) -> Result<String, GitError> {
        self.store.without_known().await
    }

    /// A free name next to the settings.
    pub fn name(&self, name: &str) -> PathBuf {
        self.temp.path.join(name)
    }

    /// A file for the output of a command.
    pub fn output(&self, name: &str) -> Result<(PathBuf, File), GitError> {
        let path = self.name(name);
        let file = File::create(&path);
        let file = file.map_err(|error| GitError::file(&path, &error))?;
        Ok((path, file))
    }

    /// A list for the input of a command. It lies next to the settings.
    pub fn list(&self, lines: &[u8]) -> Result<File, GitError> {
        input(&self.temp.path, lines)
    }
}

fn fill(place: &Path, data: &Path, settings: &str, ignored: &[u8]) -> std::io::Result<()> {
    fs::create_dir(place.join("info"))?;
    for name in LINKS {
        symlink(data.join(name), place.join(name))?;
    }
    fs::write(place.join("HEAD"), "ref: refs/heads/none\n")?;
    fs::write(place.join("ignored"), ignored)?;
    let list = place.join("ignored");
    let list = super::layout::quoted(&list.to_string_lossy());
    let settings = format!("{settings}[core]\n\texcludesFile = {list}\n");
    fs::write(place.join("config"), settings)
}

/// For an agent, only the files with objects are taken over. Others that lie
/// with them can name more places with objects, or tell Git wrong parents.
fn fill_objects(place: &Path, data: &Path, borrows: Option<&Path>) -> std::io::Result<()> {
    let objects = data.join("objects");
    let Some(store) = borrows else {
        return symlink(objects, place.join("objects"));
    };
    for name in ["objects", ALONE] {
        let folder = place.join(name);
        fs::create_dir_all(folder.join("info"))?;
        let parts = (0..=0xff).map(|part| format!("{part:02x}"));
        for part in parts.chain(["pack".to_string()]) {
            symlink(objects.join(&part), folder.join(&part))?;
        }
    }
    let line = [store.as_os_str().as_bytes(), b"\n"].concat();
    fs::write(place.join("objects/info/alternates"), line)
}

/// Git would wait forever for what comes out of a pipe.
fn check_files(data: &Path) -> Result<(), GitError> {
    let mut pipe = None;
    let walked = Place::open(data).and_then(|place| {
        place.walk_folders(&mut |path, inside| {
            let found = inside.iter().find(|(_, kind)| kind.is_fifo());
            pipe = pipe
                .take()
                .or(found.map(|(name, _)| data.join(path).join(name)));
            pipe.is_none()
        })
    });
    walked.map_err(|error| GitError::file(data, &error))?;
    pipe.map_or(Ok(()), |pipe| Err(GitError::NotAFile(pipe)))
}

/// Writes a list to a file, since a command could stop reading while we write.
pub(super) fn input(folder: &Path, lines: &[u8]) -> Result<File, GitError> {
    let path = folder.join(uuid::Uuid::new_v4().to_string());
    let written = fs::write(&path, lines).and_then(|()| File::open(&path));
    written.map_err(|error| GitError::file(path, &error))
}
