//! Finds the local repos that have a remote on GitHub.

use std::fs;
use std::path::{Path, PathBuf};

use crate::domain::is_github_repo;

const GITHUB: &str = "github.com";
const SKIPPED: [&str; 2] = ["node_modules", "target"];

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FoundRepo {
    pub path: PathBuf,
    /// `owner/name` on GitHub. The remote address is not kept, as it may hold a login.
    pub github: String,
}

/// Searches `root` and up to `depth` folders below it, without following links.
pub fn find_repos(root: &Path, depth: usize) -> Vec<FoundRepo> {
    let mut found = Vec::new();
    search(root, depth, &mut found);
    found.sort_by(|a, b| a.path.cmp(&b.path));
    found
}

fn search(folder: &Path, depth: usize, found: &mut Vec<FoundRepo>) {
    // Not a second working folder of a repo, whose first one is found by itself.
    let git = folder.join(".git");
    let is_repo = git.symlink_metadata().is_ok_and(|git| git.is_dir());
    if let Some(github) = is_repo.then(|| remote_in(&git, GITHUB)).flatten() {
        found.push(FoundRepo {
            path: folder.to_path_buf(),
            github,
        });
    }
    if depth == 0 {
        return;
    }
    // A folder that cannot be read is left out.
    let Ok(entries) = fs::read_dir(folder) else {
        return;
    };
    for entry in entries.flatten() {
        // The type of the entry itself: a link to a folder is not a folder here.
        let is_folder = entry.file_type().is_ok_and(|kind| kind.is_dir());
        let name = entry.file_name();
        let skipped = name
            .to_str()
            .is_none_or(|name| name.starts_with('.') || SKIPPED.contains(&name));
        if is_folder && !skipped {
            search(&entry.path(), depth - 1, found);
        }
    }
}

/// `owner/name` of the first remote on this host of GitHub. `None` if the folder has
/// none, or is no repo.
pub fn github_remote(folder: &Path, host: &str) -> Option<String> {
    let git = folder.join(".git");
    if git.is_dir() {
        return remote_in(&git, host);
    }
    // A second working folder only names the place of its data, and that names the
    // one that all of them share.
    let place = fs::read_to_string(&git).ok()?;
    let place = folder.join(place.trim().strip_prefix("gitdir:")?.trim());
    let shared = fs::read_to_string(place.join("commondir"));
    let shared = shared.map_or_else(|_| place.clone(), |shared| place.join(shared.trim()));
    remote_in(&shared, host)
}

fn remote_in(git: &Path, host: &str) -> Option<String> {
    let config = fs::read_to_string(git.join("config")).ok()?;
    let mut in_remote = false;
    for line in config.lines().map(str::trim) {
        if line.starts_with('[') {
            in_remote = line.starts_with("[remote ");
        } else if in_remote
            && let Some((key, url)) = line.split_once('=')
            && key.trim() == "url"
            && let Some(name) = on_github(url.trim(), host)
        {
            return Some(name);
        }
    }
    None
}

/// `owner/name` if the address is on this host.
fn on_github(url: &str, wanted: &str) -> Option<String> {
    let (host, path) = match url.split_once("://") {
        Some((_, rest)) => rest.split_once('/')?,
        None => url.split_once(':')?,
    };
    let host = host.rsplit('@').next()?;
    // The second one is GitHub's address for SSH over the HTTPS port.
    let is_other_port = wanted == GITHUB && host.eq_ignore_ascii_case("ssh.github.com:443");
    if !(host.eq_ignore_ascii_case(wanted) || is_other_port) {
        return None;
    }
    let path = path.trim_end_matches('/');
    let path = path.strip_suffix(".git").unwrap_or(path);
    is_github_repo(path).then(|| path.to_string())
}
