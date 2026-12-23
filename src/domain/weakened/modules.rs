//! Files with tests that Rust no longer finds, because no `mod` names them.

use std::collections::{HashMap, HashSet};

use super::reading::{file_name, folders};

/// A line such as `mod tests;`, which brings in another file.
#[derive(Debug)]
pub(super) struct Module {
    pub name: String,
    /// The text of its `#[path = "..."]`.
    pub path: Option<String>,
    /// The modules around it, or nothing if there are too many.
    pub around: Option<Vec<String>>,
    /// Whether its name or its condition says that it has tests.
    pub has_tests: bool,
    pub line: u32,
}

impl Module {
    /// The files that it can mean, if it stands in the file `path`.
    fn files(&self, path: &str) -> Vec<String> {
        let folder = path.rsplit_once('/').map_or("", |(folder, _)| folder);
        let stem = file_name(path).trim_end_matches(".rs");
        // Such a file starts a crate, so its modules lie next to it.
        let is_start = matches!(stem, "mod" | "lib" | "main" | "build");
        let may_start = folders(path)
            .next()
            .is_some_and(|part| matches!(part, "tests" | "examples" | "benches" | "bin"));
        let Some(around) = &self.around else {
            return Vec::new();
        };
        let own = join(folder, stem);
        let bases = match (is_start, may_start) {
            (true, _) => vec![folder.to_string()],
            (false, true) => vec![folder.to_string(), own],
            (false, false) => vec![own],
        };
        if let Some(path) = &self.path {
            let bases = if around.is_empty() {
                vec![folder.to_string()]
            } else {
                bases
            };
            return bases
                .iter()
                .map(|base| join(&join(base, &around.join("/")), path))
                .collect();
        }
        bases
            .iter()
            .map(|base| join(&join(base, &around.join("/")), &self.name))
            .flat_map(|path| [format!("{path}.rs"), format!("{path}/mod.rs")])
            .collect()
    }
}

/// Puts two paths together and works out `.` and `..`.
fn join(folder: &str, path: &str) -> String {
    let mut parts: Vec<&str> = Vec::new();
    for part in folder.split('/').chain(path.split(['/', '\\'])) {
        match part {
            "" | "." => {}
            ".." => {
                parts.pop();
            }
            _ => parts.push(part),
        }
    }
    parts.join("/")
}

/// Whether Cargo finds a file without a `mod`.
fn is_start(path: &str) -> bool {
    let mut folders = folders(path);
    let known = ["tests", "examples", "benches", "bin"];
    let is_known = |part: Option<&str>| part.is_some_and(|part| known.contains(&part));
    match file_name(path) {
        "lib.rs" | "build.rs" => true,
        "main.rs" => folders.next() == Some("src") || is_known(folders.next()),
        _ => is_known(folders.next()),
    }
}

/// What happened to a file with tests.
pub(super) struct Target {
    /// The files that have its tests now.
    pub now: Vec<String>,
    /// Whether the file itself is gone.
    pub is_gone: bool,
    /// Whether it had tests before.
    pub had_tests: bool,
}

/// A module whose tests nobody finds any more.
pub(super) struct Gone {
    /// The file that named it, and which of its modules it is.
    pub at: (usize, usize),
    /// Whether it had tests. If its file did not change, nobody knows.
    pub is_sure: bool,
}

/// The modules in `old` whose tests no `mod` in `new` names. `targets` are the changed files by
/// their old path, `kept` those that were there before under the same path.
pub(super) fn lost<'a>(
    old: &[(&'a str, &'a [Module])],
    new: &[(&'a str, &'a [Module])],
    targets: &HashMap<&str, Target>,
    kept: &HashSet<&str>,
) -> Vec<Gone> {
    let named: HashSet<String> = new
        .iter()
        .flat_map(|(path, modules)| modules.iter().flat_map(|it| it.files(path)))
        .collect();
    let mut lost = Vec::new();
    for (file, (path, modules)) in old.iter().enumerate() {
        for (i, module) in modules.iter().enumerate() {
            let files = module.files(path);
            let target = files.iter().find_map(|path| targets.get(path.as_str()));
            let has_tests = module.has_tests || target.is_some_and(|it| it.had_tests);
            // Its file changed, so it is known that it has none.
            if !has_tests && target.is_some() {
                continue;
            }
            let is_found = match target {
                Some(target) => target.now.iter().all(|path| {
                    let is_other = target.is_gone && kept.contains(path.as_str());
                    named.contains(path) || is_start(path) || is_other
                }),
                // The file did not change, so it has to have its name still.
                None if files.is_empty() => new.iter().any(|(other, new)| {
                    other == path && new.iter().any(|it| it.name == module.name)
                }),
                None => files.iter().any(|path| named.contains(path)),
            };
            let is_start = || files.iter().any(|path| is_start(path));
            if !is_found && (has_tests || !is_start()) {
                lost.push(Gone {
                    at: (file, i),
                    is_sure: has_tests,
                });
            }
        }
    }
    lost
}
