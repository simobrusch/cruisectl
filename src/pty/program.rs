//! Finds a program, and finds out beforehand why it could not start. In a
//! sandbox the reason would only show up as text in the terminal.

use std::env::split_paths;
use std::ffi::OsStr;
use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::os::unix::ffi::OsStrExt;
use std::path::{Path, PathBuf};

use rustix::fs::{Access, access};

use super::StartError;

/// Where to look without a `PATH`.
const USUAL: &str = "/usr/local/bin:/usr/bin:/bin";
/// The kernel reads no more of the first line either.
const FIRST_LINE: u64 = 256;
/// The part of an ELF file that names its loader.
const LOADER: u32 = 3;

/// The full path of a program. A link in it stays as it is, since programs look
/// at the name that they were started with.
pub(super) fn find(
    program: &Path,
    path: Option<&str>,
    folder: &Path,
) -> Result<PathBuf, StartError> {
    if program.as_os_str().as_bytes().contains(&b'/') {
        let file = folder.join(program);
        return match file.metadata() {
            Err(_) => Err(StartError::NoProgram(file)),
            Ok(_) if !is_runnable(&file) => Err(StartError::NotRunnable(file)),
            Ok(_) => Ok(file),
        };
    }
    find_by_name(program.as_os_str(), path, &|_| true)
        .ok_or_else(|| StartError::NoProgram(program.into()))
}

/// Relative folders in `PATH` don't count.
fn find_by_name(
    name: &OsStr,
    path: Option<&str>,
    is_visible: &dyn Fn(&Path) -> bool,
) -> Option<PathBuf> {
    let folders = split_paths(path.unwrap_or(USUAL));
    let mut files = folders.map(|folder| folder.join(name));
    files.find(|file| file.is_absolute() && is_runnable(file) && is_visible(file))
}

fn is_runnable(file: &Path) -> bool {
    file.is_file() && access(file, Access::EXEC_OK).is_ok()
}

/// Looks for what runs the program: the first line of a script or the loader.
/// `is_visible` says what the program can see.
pub(super) fn check_interpreter(
    program: &Path,
    path: Option<&str>,
    is_visible: &dyn Fn(&Path) -> bool,
) -> Result<(), PathBuf> {
    // One that can only be run and not read can't be checked.
    let Some(needed) = needed(program) else {
        return Ok(());
    };
    let interpreter = PathBuf::from(OsStr::from_bytes(&needed[0]));
    if !is_runnable(&interpreter) || !is_visible(&interpreter) {
        return Err(interpreter);
    }
    if interpreter.file_name() != Some(OsStr::new("env")) {
        return Ok(());
    }
    let is_name = |word: &&Vec<u8>| !word.starts_with(b"-") && !word.contains(&b'=');
    let Some(name) = needed[1..].iter().find(is_name) else {
        return Ok(());
    };
    let name = OsStr::from_bytes(name);
    let is_there =
        name.as_bytes().contains(&b'/') || find_by_name(name, path, is_visible).is_some();
    if is_there { Ok(()) } else { Err(name.into()) }
}

/// The interpreter with its arguments. Never empty.
fn needed(program: &Path) -> Option<Vec<Vec<u8>>> {
    let mut file = File::open(program).ok()?;
    let mut start = Vec::new();
    file.by_ref()
        .take(FIRST_LINE)
        .read_to_end(&mut start)
        .ok()?;
    if let Some(line) = start.strip_prefix(b"#!") {
        let line = line.split(|byte| *byte == b'\n').next()?;
        let words = line.split(|byte| b" \t\r".contains(byte));
        let words: Vec<_> = words.filter(|word| !word.is_empty()).collect();
        return (!words.is_empty()).then(|| words.into_iter().map(<[u8]>::to_vec).collect());
    }
    Some(vec![loader(&mut file, &start)?])
}

/// `None` if there is none, or for a kind of file that we don't know.
fn loader(file: &mut File, start: &[u8]) -> Option<Vec<u8>> {
    // 64 bits, with the lowest byte first.
    if !start.starts_with(b"\x7fELF\x02\x01") {
        return None;
    }
    let table = number::<8>(start, 32)?;
    let (size, count) = (number::<2>(start, 54)?, number::<2>(start, 56)?);
    for index in 0..count {
        let part = read_at(file, table.checked_add(index * size)?, 40)?;
        if number::<4>(&part, 0)? == u64::from(LOADER) {
            let length = number::<8>(&part, 32)?.min(4096);
            let mut name = read_at(file, number::<8>(&part, 8)?, length)?;
            name.retain(|byte| *byte != 0);
            return Some(name);
        }
    }
    None
}

fn read_at(file: &mut File, place: u64, length: u64) -> Option<Vec<u8>> {
    let mut bytes = Vec::new();
    file.seek(SeekFrom::Start(place)).ok()?;
    file.take(length).read_to_end(&mut bytes).ok()?;
    Some(bytes)
}

fn number<const N: usize>(bytes: &[u8], place: usize) -> Option<u64> {
    let bytes = bytes.get(place..place + N)?;
    let mut all = [0; 8];
    all[..N].copy_from_slice(bytes);
    Some(u64::from_le_bytes(all))
}
