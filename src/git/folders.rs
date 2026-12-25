//! Reads the folders of commits one after the other, as far as they are needed.

use tokio::io::{AsyncBufRead, AsyncBufReadExt, AsyncReadExt, AsyncWriteExt};

use super::error::GitError;
use super::run::Talk;
use super::stand_in::StandIn;

/// Has room for more than a million files. Those of an agent are smaller.
const LARGEST: usize = 64 * 1024 * 1024;
/// How many questions are put together before they are sent.
const AT_ONCE: usize = 500;
/// From here on, a Git command of its own is faster: it doesn't have to send
/// each answer alone.
const MANY: usize = 2000;

/// The ID of a folder. The rest is zero if IDs are shorter.
pub(super) type Id = [u8; 32];

/// Where folders come from.
pub(super) trait Folders {
    /// The bytes of an ID.
    fn length(&self) -> usize;

    /// Hands each folder to `each` in this order, as Git stores it. An error of
    /// `each` ends the reading.
    fn read(
        &mut self,
        ids: &[Id],
        each: impl FnMut(Vec<u8>) -> Result<(), GitError> + Send,
    ) -> impl Future<Output = Result<(), GitError>> + Send;
}

/// Asks one Git command for all of them.
pub(super) struct FromGit<'a> {
    stand_in: &'a StandIn<'a>,
    length: usize,
    talk: Option<Talk>,
}

impl<'a> FromGit<'a> {
    pub fn new(stand_in: &'a StandIn<'a>, length: usize) -> Self {
        Self {
            stand_in,
            length,
            talk: None,
        }
    }
}

impl Folders for FromGit<'_> {
    fn length(&self) -> usize {
        self.length
    }

    async fn read(
        &mut self,
        ids: &[Id],
        each: impl FnMut(Vec<u8>) -> Result<(), GitError> + Send,
    ) -> Result<(), GitError> {
        let names = Names {
            ids,
            length: self.length,
        };
        if ids.len() > MANY {
            let mut talk = self.stand_in.talk(["cat-file", "--batch", "--buffer"])?;
            return ask(&mut talk, names, each, true).await;
        }
        // It only comes back if all goes well. Otherwise answers would be left.
        let mut talk = match self.talk.take() {
            Some(talk) => talk,
            None => self.stand_in.talk(["cat-file", "--batch"])?,
        };
        ask(&mut talk, names, each, false).await?;
        self.talk = Some(talk);
        Ok(())
    }
}

/// The IDs as Git writes them.
#[derive(Clone, Copy)]
struct Names<'a> {
    ids: &'a [Id],
    length: usize,
}

impl Names<'_> {
    fn of(self, id: &Id) -> String {
        hex(&id[..self.length])
    }
}

/// Asks for all of these and hands the answers on. After the `last` ones, Git
/// gets no more questions.
async fn ask(
    talk: &mut Talk,
    names: Names<'_>,
    mut each: impl FnMut(Vec<u8>) -> Result<(), GitError>,
    last: bool,
) -> Result<(), GitError> {
    let (questions, answers) = (&mut talk.questions, &mut talk.answers);
    let ask = async {
        for some in names.ids.chunks(AT_ONCE) {
            let Some(open) = questions.as_mut() else {
                break;
            };
            let lines: String = some.iter().map(|id| names.of(id) + "\n").collect();
            let sent = open.write_all(lines.as_bytes()).await;
            sent.map_err(|error| failed(&error))?;
        }
        if last {
            *questions = None;
        }
        Ok(())
    };
    let answer = async {
        for id in names.ids {
            let folder = read_one(answers, &names.of(id)).await;
            each(folder.map_err(|error| failed(&error))?)?;
        }
        Ok(())
    };
    let mut answer = std::pin::pin!(answer);
    // Git may write only as long as somebody reads, so both go on together.
    tokio::select! {
        done = &mut answer => done,
        asked = ask => match asked {
            Ok(()) => answer.await,
            Err(error) => Err(error),
        },
    }
}

fn failed(error: &std::io::Error) -> GitError {
    GitError::Failed(format!(
        "a folder in a commit can't be read ({})",
        error.kind()
    ))
}

/// Reads one answer of `git cat-file --batch`.
async fn read_one(
    source: &mut (impl AsyncBufRead + Unpin),
    name: &str,
) -> std::io::Result<Vec<u8>> {
    let mut line = String::new();
    source.read_line(&mut line).await?;
    let facts = line.strip_prefix(name);
    let size = facts.and_then(|facts| facts.strip_prefix(" tree ")?.trim_end().parse().ok());
    let size: usize = size.ok_or(std::io::ErrorKind::InvalidData)?;
    if size > LARGEST {
        return Err(std::io::ErrorKind::FileTooLarge.into());
    }
    let mut content = vec![0; size + 1];
    source.read_exact(&mut content).await?;
    content.pop();
    Ok(content)
}

fn hex(id: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let digit = |half: u8| char::from(DIGITS[usize::from(half)]);
    let mut text = String::with_capacity(2 * id.len() + 1);
    for byte in id {
        text.push(digit(byte >> 4));
        text.push(digit(byte & 15));
    }
    text
}

/// One thing in a folder.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Entry<'a> {
    mode: &'a [u8],
    pub name: &'a [u8],
    id: &'a [u8],
}

impl Entry<'_> {
    /// The ID, if this is a folder.
    pub fn folder(&self) -> Option<Id> {
        let is_folder = matches!(self.mode, b"40000" | b"040000");
        is_folder.then(|| padded(self.id))
    }

    /// As Git sorts them: a folder counts with a `/` at its end.
    pub fn order(&self, other: &Self) -> std::cmp::Ordering {
        let both = self.name.len().min(other.name.len());
        let next = |entry: &Self| {
            let end = if entry.folder().is_some() { b'/' } else { 0 };
            entry.name.get(both).copied().unwrap_or(end)
        };
        let start = self.name[..both].cmp(&other.name[..both]);
        start.then_with(|| next(self).cmp(&next(other)))
    }
}

pub(super) fn padded(id: &[u8]) -> Id {
    let mut all = [0; 32];
    all[..id.len()].copy_from_slice(id);
    all
}

/// Reads entries such as `40000 name<nul>`, each with the bytes of an ID.
pub(super) struct Entries<'a> {
    rest: &'a [u8],
    length: usize,
}

impl<'a> Entries<'a> {
    pub fn new(folder: &'a [u8], length: usize) -> Self {
        Self {
            rest: folder,
            length,
        }
    }

    /// At the end: whether it made sense to there.
    pub fn is_done(&self) -> bool {
        self.rest.is_empty()
    }

    fn split(&self) -> Option<(Entry<'a>, &'a [u8])> {
        let end = self.rest.iter().position(|byte| *byte == 0)?;
        let (facts, rest) = (&self.rest[..end], &self.rest[end + 1..]);
        let (id, rest) = rest.split_at_checked(self.length)?;
        let space = facts.iter().position(|byte| *byte == b' ')?;
        let (mode, name) = (&facts[..space], &facts[space + 1..]);
        Some((Entry { mode, name, id }, rest))
    }
}

impl<'a> Iterator for Entries<'a> {
    type Item = Entry<'a>;

    fn next(&mut self) -> Option<Entry<'a>> {
        let (entry, rest) = self.split()?;
        self.rest = rest;
        Some(entry)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn what_makes_no_sense_is_an_error() {
        for text in [
            "",
            "00 missing\n",
            "00 blob 0\n\n",
            "00 tree 99999999999\n",
            "00 tree 5\n40000",
            "0 tree 0\n\n",
            "01 tree 0\n\n",
        ] {
            let read = read_one(&mut text.as_bytes(), "00").await;
            assert!(read.is_err(), "{text}");
        }
        let read = read_one(&mut &b"00 tree 3\nabc\n"[..], "00").await;
        let content = read.expect("a folder");
        let mut entries = Entries::new(&content, 1);
        assert!(entries.next().is_none() && !entries.is_done());
        let mut entries = Entries::new(b"40000 a\0\x01", 1);
        assert!(entries.next().is_some() && entries.is_done());
    }

    #[test]
    fn a_folder_is_sorted_as_git_does_it() {
        let entry = |mode, name| Entry {
            mode,
            name,
            id: b"",
        };
        let sorted = [
            entry(&b"100644"[..], &b"a"[..]),
            entry(b"100644", b"a.b"),
            entry(b"40000", b"a"),
            entry(b"100644", b"a0"),
            entry(b"40000", b"b"),
        ];
        for (at, one) in sorted.iter().enumerate() {
            for (other_at, other) in sorted.iter().enumerate() {
                assert_eq!(one.order(other), at.cmp(&other_at), "{one:?} {other:?}");
            }
        }
    }
}
