//! The computer, Jira and the windows of the random test.

use std::cell::Cell;
use std::fs::File;
use std::io;
use std::panic::{AssertUnwindSafe, catch_unwind};

use super::super::disk::{half, with_disk, write_all};
use super::super::*;

/// In seconds. With the slowest request, Jira still finds a story within
/// `SEARCH_DELAY`.
pub(super) const SEARCH_IS_LATE: i64 = 85;

#[derive(Clone, Copy, PartialEq)]
pub(super) enum Crash {
    Half,
    BeforeRename,
    AfterRename,
}

thread_local! {
    static CRASH: Cell<Option<Crash>> = const { Cell::new(None) };
    /// What the clock of the computer shows, in seconds.
    pub(super) static CLOCK: Cell<i64> = const { Cell::new(0) };
}

pub(super) fn now() -> Timestamp {
    Timestamp::from_second(CLOCK.get()).expect("a time")
}

pub(super) fn write(file: &mut File, bytes: &[u8]) -> io::Result<()> {
    if CRASH.get() == Some(Crash::Half) {
        half(file, bytes)?;
        panic!("crashes on purpose");
    }
    write_all(file, bytes)
}

pub(super) fn rename(from: &Path, to: &Path) -> io::Result<()> {
    assert!(
        CRASH.get() != Some(Crash::BeforeRename),
        "crashes on purpose"
    );
    fs::rename(from, to)?;
    assert!(
        CRASH.get() != Some(Crash::AfterRename),
        "crashes on purpose"
    );
    Ok(())
}

pub(super) struct Story {
    pub(super) mark: Uuid,
    pub(super) text: String,
    pub(super) at: i64,
}

/// What a window does between two steps of the other one.
pub(super) enum Work {
    Nothing,
    /// The search before a try found nothing.
    Searched(Draft),
    /// The draft is saved as sent since this time.
    Sending(Draft, i64),
}

pub(super) struct Window {
    pub(super) drafts: Vec<Draft>,
    pub(super) work: Work,
}

impl Window {
    pub(super) fn new() -> Self {
        Self {
            drafts: Vec::new(),
            work: Work::Nothing,
        }
    }
}

pub(super) struct World {
    pub(super) home: Home,
    pub(super) store: DraftStore,
    pub(super) random: fastrand::Rng,
    /// Runs on whatever happens to the clock of the computer.
    pub(super) time: i64,
    pub(super) stories: Vec<Story>,
    pub(super) windows: [Window; 2],
    /// Every text that a save took.
    pub(super) texts: Vec<String>,
    pub(super) typed: usize,
    /// When a draft was last saved as sent, in the time of the world.
    pub(super) last_try: i64,
    /// How far the clock is ahead.
    pub(super) ahead: i64,
    /// How often a draft was sent once more.
    pub(super) again: usize,
}

/// The window crashed.
pub(super) struct Crashed;

impl World {
    pub(super) fn new(seed: u64) -> Self {
        let home = Home::new();
        let store = home.store("work");
        let sync = |_: &Path| Ok(());
        let disk = Disk {
            write,
            rename,
            sync,
            now,
        };
        CLOCK.set(1_000_000);
        CRASH.set(None);
        Self {
            store: with_disk(&store, disk),
            home,
            random: fastrand::Rng::with_seed(seed),
            time: 0,
            stories: Vec::new(),
            windows: [Window::new(), Window::new()],
            texts: Vec::new(),
            typed: 0,
            last_try: -1_000,
            ahead: 0,
            again: 0,
        }
    }

    /// Runs something of the store that may crash on the way. Sometimes only that
    /// ends and not the program, which then tries again.
    pub(super) fn run<T>(&mut self, run: impl Fn(&DraftStore) -> T) -> Result<T, Crashed> {
        let crashes = [Crash::Half, Crash::BeforeRename, Crash::AfterRename];
        loop {
            let crash = (self.random.u8(..100) < 8).then(|| crashes[self.random.usize(..3)]);
            CRASH.set(crash);
            let done = catch_unwind(AssertUnwindSafe(|| run(&self.store)));
            CRASH.set(None);
            // After the renaming, nothing is left that could end only the save.
            let goes_on = crash != Some(Crash::AfterRename) && self.random.bool();
            match done {
                Ok(done) => return Ok(done),
                Err(_) if goes_on => {}
                Err(_) => return Err(Crashed),
            }
        }
    }

    /// Saves this version of a draft, which the window may not have saved so far.
    /// The store has its text from then on.
    pub(super) fn save(&mut self, at: usize, draft: &Draft) -> Result<Option<Saved>, Crashed> {
        let Ok(result) = self.run(|store| store.save(draft)) else {
            self.keep_if_on_disk(draft);
            return Err(Crashed);
        };
        self.texts.push(draft.text.clone());
        match result {
            Ok(saved) => {
                self.replace(at, draft.id, [Some(draft.after(&saved)), None]);
                Ok(Some(saved))
            }
            Err(DraftError::Changed { other, kept }) => {
                self.replace(
                    at,
                    draft.id,
                    [other, kept].map(|draft| draft.map(|draft| *draft)),
                );
                Ok(None)
            }
            Err(error) => panic!("{error}"),
        }
    }

    /// If all of it reached the disk before a crash, it has to be found again.
    pub(super) fn keep_if_on_disk(&mut self, draft: &Draft) {
        let whole = on_disk(&self.store).contains(&draft.text);
        self.texts.extend(whole.then(|| draft.text.clone()));
    }

    pub(super) fn replace(&mut self, at: usize, id: Uuid, new: [Option<Draft>; 2]) {
        let drafts = &mut self.windows[at].drafts;
        drafts.retain(|draft| draft.id != id);
        drafts.extend(new.into_iter().flatten());
    }

    pub(super) fn pick(&mut self, at: usize) -> Option<Draft> {
        let drafts = &self.windows[at].drafts;
        (!drafts.is_empty()).then(|| drafts[self.random.usize(..drafts.len())].clone())
    }

    /// The first of these marks under which Jira finds a story by now.
    pub(super) fn search(&self, draft: &Draft) -> Option<Uuid> {
        let is_found = |story: &&Story| {
            self.time >= story.at + SEARCH_IS_LATE && draft.marks().contains(&story.mark)
        };
        self.stories.iter().find(is_found).map(|story| story.mark)
    }

    /// The version that the window has now, perhaps with text it didn't save.
    pub(super) fn current(&self, at: usize, draft: &Draft) -> Option<Draft> {
        let mut drafts = self.windows[at].drafts.iter();
        drafts.find(|other| other.id == draft.id).cloned()
    }

    pub(super) fn created(&mut self, at: usize, draft: &Draft, mark: Uuid) -> Result<(), Crashed> {
        let draft = &self.current(at, draft).unwrap_or_else(|| draft.clone());
        let Ok(removal) = self.run(|store| store.created(draft, mark)) else {
            self.keep_if_on_disk(draft);
            return Err(Crashed);
        };
        self.texts.push(draft.text.clone());
        let left = match removal.expect("removes") {
            Removal::Gone => [None, None],
            Removal::Kept { kept, other } => [kept, other],
        };
        self.replace(at, draft.id, left.map(|draft| draft.map(|draft| *draft)));
        Ok(())
    }
}

pub(super) fn all_readable(store: &DraftStore) -> Vec<Draft> {
    store.all().expect("lists").drafts
}

/// The texts of all whole files, also of those that a crash left. This is no way
/// to look for drafts, as that would bring them in order first.
pub(super) fn on_disk(store: &DraftStore) -> Vec<String> {
    let text = |name: String| {
        let bytes = fs::read(store.folder.join(name)).expect("read");
        let json: Value = serde_json::from_slice(&bytes).ok()?;
        Some(json["draft"]["text"].as_str()?.to_string())
    };
    if store.folder.exists() {
        files(store).into_iter().filter_map(text).collect()
    } else {
        Vec::new()
    }
}
