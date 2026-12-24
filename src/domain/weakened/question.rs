//! The one question about the files that control the checks.
//!
//! A list of bad changes is never complete. So `controls.rs` and `used.rs` say which
//! files matter, `harmless.rs` which changes to them are nothing, and everything else
//! asks.

use super::difference::{Difference, changed_lines, visible};
use super::harmless::judge;
use super::used::UsedByChecks;
use super::{ControlFile, Controls, FilePair, Text, WeakId};

/// How many changed lines one file shows, and all files together.
const MAX_LINES: usize = 100;
const MAX_ALL_LINES: usize = 1000;
/// Larger files, and more of them, aren't compared. It would take too long.
pub(super) const MAX_BYTES: usize = 1 << 18;
const MAX_ALL_BYTES: usize = 1 << 20;
/// How many changed files times patterns are compared.
const MAX_COMPARISONS: usize = 2_000_000;

pub(super) fn ask(files: &[FilePair], used: &UsedByChecks) -> Option<Controls> {
    let is_too_many = files.len().saturating_mul(used.patterns()) > MAX_COMPARISONS;
    let too_many = "Too many files changed to look for each of them in what the checks use, \
        so every changed file counts.";
    let all_count = used.cut().or(is_too_many.then_some(too_many));
    let controls = |path: &str| all_count.is_some() || used.controls(path);
    let files = files
        .iter()
        .filter(|file| controls(&file.path) || file.old_path.as_deref().is_some_and(controls));
    let (mut parts, mut asked, mut left) = (Vec::new(), Vec::new(), MAX_ALL_LINES);
    let mut size = 0;
    for file in files {
        size += size_of(file);
        let is_too_much = size > MAX_ALL_BYTES;
        if let Some(mut found) = look(file, is_too_much, left.min(MAX_LINES)) {
            found.words.extend(all_count.map(String::from));
            left -= found.lines.len();
            parts.extend([file.path.as_str(), file.path_before()]);
            parts.extend(content(file.was.as_ref()));
            parts.extend(content(file.now.as_ref()));
            asked.push(found);
        }
    }
    (!asked.is_empty()).then(|| Controls {
        id: WeakId::tagged("controls", &parts),
        files: asked,
    })
}

/// How much there is to compare.
fn size_of(file: &FilePair) -> usize {
    let sizes = [&file.was, &file.now].map(|text| match text {
        Some(Text::Whole(text)) if text.len() <= MAX_BYTES => text.len(),
        _ => 0,
    });
    sizes.iter().sum()
}

fn content(text: Option<&Text>) -> [&str; 2] {
    match text {
        None => ["none", ""],
        Some(Text::Whole(text)) => ["whole", text],
        Some(Text::TooLarge(hash)) => ["too large", hash],
        Some(Text::NotText(hash)) => ["no text", hash],
    }
}

/// `None` if the change is certainly harmless.
fn look(file: &FilePair, is_too_much: bool, max_lines: usize) -> Option<ControlFile> {
    let mut words: Vec<String> = Vec::new();
    let is_moved = file.path_before() != file.path;
    let sentence = match (&file.was, &file.now) {
        (None, _) => Some("This file is new."),
        (_, None) => Some("This file is gone."),
        _ if is_moved => Some("This file is in another place, or has another name."),
        _ => None,
    };
    words.extend(sentence.map(String::from));
    let texts = [&file.was, &file.now].map(|text| read(text.as_ref(), is_too_much));
    let mut found = Difference::default();
    match texts {
        [Ok(was), Ok(now)] => {
            if sentence.is_none() {
                let verdict = judge(&file.path, was, now);
                if verdict.is_harmless {
                    return None;
                }
                words.extend(verdict.falls);
            }
            found = changed_lines(&file.path, was, now, max_lines);
            let is_same = found.lines.is_empty() && found.hidden_old + found.hidden_new == 0;
            if is_same && sentence.is_none() {
                words.push("Its lines are the same. Its mode or its last line end changed.".into());
            }
        }
        [Err(why), _] | [_, Err(why)] => {
            words.push(format!("cruisectl can't show what changed: {why}."));
        }
    }
    Some(ControlFile {
        path: visible(&file.path),
        old_path: is_moved.then(|| visible(file.path_before())),
        words,
        lines: found.lines,
        hidden_old: found.hidden_old,
        hidden_new: found.hidden_new,
    })
}

fn read(text: Option<&Text>, is_too_much: bool) -> Result<&str, &'static str> {
    match text {
        None => Ok(""),
        Some(Text::NotText(_)) => Err("it is no text"),
        Some(Text::Whole(text)) if text.len() > MAX_BYTES => Err("it is larger than 256 KB"),
        Some(Text::Whole(_)) if is_too_much => Err("all these files together are too large"),
        Some(Text::Whole(text)) => Ok(text),
        Some(Text::TooLarge(_)) => Err("it is too large"),
    }
}
