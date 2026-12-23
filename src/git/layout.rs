//! Writes the few files that make a folder a Git repo. So we know everything
//! that is in it, and no template of the user adds hooks.

use std::fs;
use std::io;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;

/// An empty repo in the folder `data`, which has to exist.
pub(super) struct Layout<'a> {
    pub config: String,
    /// The branch that is checked out, or would be.
    pub head: &'a str,
    /// The folder with objects that are taken from elsewhere.
    pub borrows_from: Option<&'a Path>,
    /// Lines with a commit and the full name of a branch or tag.
    pub refs: &'a [u8],
}

impl Layout<'_> {
    pub fn write(&self, data: &Path) -> io::Result<()> {
        for name in ["refs/heads", "objects/info", "objects/pack", "info"] {
            fs::create_dir_all(data.join(name))?;
        }
        fs::write(
            data.join("HEAD"),
            format!("ref: refs/heads/{}\n", self.head),
        )?;
        fs::write(data.join("config"), &self.config)?;
        if !self.refs.is_empty() {
            fs::write(data.join("packed-refs"), self.refs)?;
        }
        let Some(objects) = self.borrows_from else {
            return Ok(());
        };
        let line = [objects.as_os_str().as_bytes(), b"\n"].concat();
        fs::write(data.join("objects/info/alternates"), line)
    }
}

/// `format` says how objects are stored, see `RepoSettings::format`.
pub(super) fn core(bare: bool, format: &str) -> String {
    format!(
        "[core]\n\trepositoryformatversion = 1\n\tbare = {bare}\n\
         \tlogallrefupdates = {}\n[gc]\n\tauto = 0\n{format}",
        !bare
    )
}

pub(super) fn quoted(value: &str) -> String {
    let value = value.replace('\\', "\\\\").replace('"', "\\\"");
    format!("\"{value}\"")
}
