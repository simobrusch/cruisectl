//! Reads the content of files that Git has.

use std::fs::File;
use std::io::{BufRead, BufReader, Read};
use std::path::Path;

use super::error::GitError;
use super::files::on_disk;
use super::stand_in::StandIn;

/// How much is read into memory.
#[derive(Clone, Copy, Debug)]
pub(super) struct Most {
    pub each: u64,
    pub together: u64,
}

/// A changed file can't be bigger than what we allow anyway.
pub(super) const ALL: Most = Most {
    each: u64::MAX,
    together: u64::MAX,
};

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum Blob {
    Whole(Vec<u8>),
    /// Over a limit, or no file at all. With its size.
    NotRead(u64),
}

/// Hands on the content of each of these, in this order. The sizes of all come
/// first, so what is over a limit isn't even read.
pub(super) async fn read_blobs<T: Send + 'static>(
    own: &StandIn<'_>,
    ids: Vec<String>,
    most: Most,
    mut each: impl FnMut(usize, Blob) -> T + Send + 'static,
) -> Result<Vec<T>, GitError> {
    let mut left = most.together;
    let sizes: Vec<(u64, bool)> = sizes_of(own, &ids)
        .await?
        .into_iter()
        .map(|size| {
            let is_read = size.is_some_and(|size: u64| size <= most.each.min(left));
            let size = size.unwrap_or(0);
            left -= if is_read { size } else { 0 };
            (size, is_read)
        })
        .collect();
    let wanted = ids.iter().zip(&sizes).filter(|(_, (_, is_read))| *is_read);
    let wanted: Vec<String> = wanted.map(|(id, _)| id.clone()).collect();
    let (path, output) = own.output(&uuid::Uuid::new_v4().to_string())?;
    if !wanted.is_empty() {
        let call = own.call(["cat-file", "--batch", "--buffer"]).long();
        own.ask(&call.input(list(own, &wanted)?).output(output))
            .await?;
    }
    on_disk(move || {
        let file = File::open(&path).map_err(|error| GitError::file(&path, &error))?;
        let mut source = BufReader::new(file);
        let blobs = sizes.into_iter().enumerate().map(|(at, (size, is_read))| {
            let blob = if is_read {
                Blob::Whole(next(&mut source, &path)?)
            } else {
                Blob::NotRead(size)
            };
            Ok(each(at, blob))
        });
        blobs.collect()
    })
    .await
}

fn list(own: &StandIn<'_>, ids: &[String]) -> Result<File, GitError> {
    own.list((ids.join("\n") + "\n").as_bytes())
}

/// How many bytes each of these has. `None` if it is no file.
pub(super) async fn sizes_of(
    own: &StandIn<'_>,
    ids: &[String],
) -> Result<Vec<Option<u64>>, GitError> {
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let words = ["cat-file", "--batch-check=%(objecttype) %(objectsize)"];
    let call = own.call(words).long().input(list(own, ids)?);
    let sizes = own.ask(&call).await?;
    let sizes = String::from_utf8_lossy(&sizes);
    let sizes = sizes.lines().map(|line| {
        let size = line.strip_prefix("blob ");
        size.and_then(|size| size.parse().ok())
    });
    let sizes: Vec<Option<u64>> = sizes.collect();
    if sizes.len() != ids.len() {
        return Err(broken());
    }
    Ok(sizes)
}

/// The content that `cat-file --batch` gives next.
pub(super) fn next(source: &mut impl BufRead, path: &Path) -> Result<Vec<u8>, GitError> {
    let failed = |error: &std::io::Error| GitError::file(path, error);
    let mut line = String::new();
    source
        .read_line(&mut line)
        .map_err(|error| failed(&error))?;
    let size = line.trim_end().rsplit(' ').next();
    let size: u64 = size.and_then(|size| size.parse().ok()).ok_or_else(broken)?;
    let mut content = Vec::new();
    let read = source.take(size + 1).read_to_end(&mut content);
    read.map_err(|error| failed(&error))?;
    if content.pop() != Some(b'\n') || content.len() as u64 != size {
        return Err(broken());
    }
    Ok(content)
}

fn broken() -> GitError {
    GitError::Failed("a file can't be read from the repo".to_string())
}

pub(super) fn one_line(text: &[u8]) -> String {
    String::from_utf8_lossy(text).trim().to_string()
}
