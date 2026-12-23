//! Looks at how big the commits of an agent are before anything unpacks them.

use std::fs::File;
use std::io::{BufRead, BufReader};
use std::path::PathBuf;

use super::entries::check_entries;
use super::error::{GitError, TooBig};
use super::files::on_disk;
use super::stand_in::StandIn;

const MB: u64 = 1024 * 1024;

/// In bytes, without compression.
#[derive(Clone, Copy, Debug)]
pub(super) struct Limits {
    pub file: u64,
    /// For a commit and for the list of the files in one folder. Git reads
    /// those into memory again and again.
    pub other: u64,
    pub together: u64,
    /// Files and folders that a commit adds to those at the remote, or changes.
    pub entries: u64,
    /// The length of all their paths.
    pub paths: u64,
}

impl Default for Limits {
    fn default() -> Self {
        Self {
            file: 100 * MB,
            other: 5 * MB,
            together: 1024 * MB,
            entries: 1_000_000,
            paths: 256 * MB,
        }
    }
}

/// Fails if anything in the commits that `wanted` names is over a limit.
/// `wanted` is as for [`pack`](super::transfer::pack).
pub(super) async fn check_sizes(
    agent: &StandIn<'_>,
    wanted: &str,
    limits: Limits,
) -> Result<(), GitError> {
    // First without a look into any of them. That takes only what the agent
    // has itself, or it would be all that was ever at the remote.
    let words = [
        "cat-file",
        "--batch-all-objects",
        "--unordered",
        "--buffer",
        "--batch-check=%(objecttype) %(objectsize) %(objectname)",
    ];
    let (all, output) = agent.output("all")?;
    let call = agent.without_store(agent.call(words)).long();
    agent.ask(&call.output(output)).await?;
    read(all, move |kind, size, name| {
        if kind != "blob" && size > limits.other {
            return Err(TooBig::Other(name.to_string()).into());
        }
        Ok(())
    })
    .await?;
    // The next step lists all of them.
    check_entries(agent, wanted, limits).await?;

    let (names, output) = agent.output("wanted")?;
    let call = agent.call(["rev-list", "--objects", "--stdin"]).long();
    let call = call.input(agent.list(wanted.as_bytes())?);
    agent.ask(&call.output(output)).await?;
    let words = [
        "cat-file",
        "--buffer",
        "--batch-check=%(objecttype) %(objectsize) %(rest)",
    ];
    let (sizes, output) = agent.output("sizes")?;
    let input = File::open(&names).map_err(|error| GitError::file(&names, &error))?;
    let call = agent.call(words).long().input(input).output(output);
    agent.ask(&call).await?;
    let mut together: u64 = 0;
    read(sizes, move |kind, size, name| {
        together = together.saturating_add(size);
        if kind == "blob" && size > limits.file {
            return Err(TooBig::File(PathBuf::from(name)).into());
        }
        if together > limits.together {
            return Err(TooBig::Together.into());
        }
        Ok(())
    })
    .await
}

/// Reads lines with a kind, a size and a name.
async fn read(
    file: PathBuf,
    mut check: impl FnMut(&str, u64, &str) -> Result<(), GitError> + Send + 'static,
) -> Result<(), GitError> {
    on_disk(move || {
        let failed = |error: &std::io::Error| GitError::file(&file, error);
        let lines = BufReader::new(File::open(&file).map_err(|error| failed(&error))?);
        for line in lines.split(b'\n') {
            let line = line.map_err(|error| failed(&error))?;
            let line = String::from_utf8_lossy(&line);
            let mut parts = line.splitn(3, ' ');
            let (kind, size) = (parts.next().unwrap_or(""), parts.next().unwrap_or(""));
            // One that is missing has no size. That fails later, by name.
            if let Ok(size) = size.parse() {
                check(kind, size, parts.next().unwrap_or(""))?;
            }
        }
        Ok(())
    })
    .await
}
