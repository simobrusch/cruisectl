use super::super::differ::NOTHING;
use super::super::listing::Entry;
use super::*;

const FAR: Duration = Duration::from_secs(60);

fn entry(text: &str) -> Entry {
    Entry {
        kind: "100644".to_string(),
        id: format!("id {text}"),
    }
}

impl Solution {
    /// Adds a file. The texts are ours, main's, the merged one, the one with our side
    /// of each conflict, and the solution.
    fn with(mut self, path: &str, texts: [&str; 5]) -> Self {
        for text in texts {
            let content = match text {
                "big" => Content::TooBig,
                text => Content::Text(text.into()),
            };
            self.texts.insert(entry(text).id, content);
        }
        let all = [
            &mut self.ours,
            &mut self.main,
            &mut self.merged,
            &mut self.clean,
            &mut self.now,
        ];
        for (entries, text) in all.into_iter().zip(texts) {
            entries.insert(path.into(), entry(text));
        }
        self.marks = 8;
        self.marks_again = 8;
        self
    }

    /// `all` is the solution with main's changes merged into it again.
    fn lacking(mut self, path: &str, now: &str, all: &str) -> Self {
        self.texts.insert(entry(all).id, Content::Text(all.into()));
        self.missing.add(change(path, now, all));
        self
    }

    fn found(&self, end: Instant) -> Vec<Missing> {
        let found = self.lacks_until(end, end).into_iter();
        found.map(|change| change.what).collect()
    }
}

fn change(path: &str, old: &str, new: &str) -> Change {
    Change {
        old_kind: entry(old).kind,
        kind: entry(new).kind,
        old_id: entry(old).id,
        id: entry(new).id,
        old_path: None,
        path: path.into(),
    }
}

fn in_conflict() -> Solution {
    let marks = |sign: &str| sign.repeat(8);
    let merged = format!(
        "1\n{} a\nours\n{} b\n{}\nmain\n{} c\n2\n",
        marks("<"),
        marks("|"),
        marks("="),
        marks(">")
    );
    let texts = ["1\nours\n2\n", "1\nmain\n2\n", &merged, "1\nours\n2\n"];
    let mut solution = Solution::default().with(
        "f",
        [texts[0], texts[1], texts[2], texts[3], "1\nours\nmain\n2\n"],
    );
    solution.conflicts.insert("f".into());
    solution
}

/// Without marks, since we have deleted the file.
fn deleted_by_us() -> Solution {
    let mut solution =
        Solution::default().with("f", ["", "1\nmain\n", "1\nmain\n", "", "1\nmain\n2\n"]);
    solution.ours.clear();
    solution.conflicts.insert("f".into());
    solution
}

#[test]
fn what_takes_too_long_is_asked_about() {
    let changed = || Solution::default().with("f", ["1\n", "1\nm\n", "1\nm\n", "1\nm\n", "1\n2\n"]);
    let mut returned = changed();
    returned.edits.add(change("f", "1\nm\n", "1\n2\n"));
    let mut new = Solution::default().with("f", ["", "", "", "", "1\n"]);
    for entries in [
        &mut new.ours,
        &mut new.main,
        &mut new.merged,
        &mut new.clean,
    ] {
        entries.clear();
    }
    let mut change = change("f", "", "1\n");
    change.old_kind = NOTHING.to_string();
    new.edits.add(change);
    // What main has deleted has to be known first.
    new.by_main.add(self::change("other", "1\n", "2\n"));
    for solution in [
        in_conflict(),
        deleted_by_us(),
        changed().lacking("f", "1\n2\n", "1\nm\n2\n"),
        returned,
        new,
    ] {
        assert_eq!(solution.found(Instant::now()), [Missing::TooLong]);
    }
    assert_eq!(in_conflict().found(Instant::now() + FAR), []);
    assert_eq!(deleted_by_us().found(Instant::now() + FAR), []);
}

#[test]
fn each_file_has_its_own_time() {
    let mut report = Report::new(Instant::now() + FAR);
    report.next_file();
    let first = report.until;
    assert!(first <= Instant::now() + FOR_ONE_FILE);
    report.next_file();
    assert!(report.until > first);
    let end = Instant::now();
    let mut report = Report::new(end);
    report.next_file();
    assert_eq!(report.until, end);
}

#[test]
fn a_question_shows_no_more_than_some_lines_of_all_files() {
    let many = "a line\n".repeat(20);
    let mut solution = Solution::default();
    for file in 0..12 {
        let texts = ["1\n", many.as_str(), &many, &many, "1\n"];
        let path = format!("f{file:02}");
        solution = solution.with(&path, texts).lacking(&path, "1\n", &many);
    }
    let shown = solution.found(Instant::now() + FAR);
    let shown = shown.iter().map(|what| match what {
        Missing::Lines { places, .. } => {
            let lines = places.iter();
            lines
                .map(|place| place.added.len() + place.removed.len())
                .sum()
        }
        _ => 0,
    });
    let shown: Vec<usize> = shown.collect();
    assert_eq!((shown.len(), shown.iter().sum::<usize>()), (12, 200));
}

/// Put together, or scanners take this file for one with keys.
fn key_text() -> String {
    format!("-----BEGIN {} KEY-----\nsecret\n", "PRIVATE")
}

#[test]
fn lines_of_a_key_are_not_shown() {
    // The key is in one version only, and the line that is missing isn't of it.
    for at in 0..4 {
        let key = key_text();
        let mut texts = ["1\n", "1\nm\n", "1\nm\n", "1\nm\n", "1\n"];
        texts[at] = &key;
        let solution = Solution::default()
            .with("f", texts)
            .lacking("f", "1\n", "1\nm\n");
        assert_eq!(
            solution.found(Instant::now() + FAR),
            [Missing::Content],
            "{at}"
        );
    }
    let texts = ["1\n", "1\nm\n", "1\nm\n", "1\nm\n", "1\n"];
    let shown = Solution::default()
        .with("f", texts)
        .lacking("f", "1\n", &key_text());
    assert_eq!(shown.found(Instant::now() + FAR), [Missing::Content]);
    let mut before = Solution::default()
        .with("f", texts)
        .with("other", [&key_text(); 5]);
    before.since_base.add(change("f", &key_text(), "1\nm\n"));
    let before = before.lacking("f", "1\n", "1\nm\n");
    assert_eq!(before.found(Instant::now() + FAR), [Missing::Content]);
    let secret = Solution::default().with("deploy.key", texts);
    let secret = secret.lacking("deploy.key", "1\n", "1\nm\n");
    assert_eq!(secret.found(Instant::now() + FAR), [Missing::Content]);
}

/// Nothing is lost, but something else in the file was changed.
#[test]
fn lines_besides_a_key_are_not_shown() {
    let [old, now] = ["a = 1\n", "a = 2\nsecret\n"].map(|text| text.to_string() + &key_text());
    let mut solution = Solution::default().with("f", [&old, &old, &old, &old, &now]);
    solution.edits.add(change("f", &old, &now));
    let found = solution.found(Instant::now() + FAR);
    let [Missing::Besides { places, .. }] = &found[..] else {
        panic!("{found:?}");
    };
    assert_eq!(places[..], []);
}

#[test]
fn a_deleted_line_that_comes_from_a_file_with_a_key_is_not_shown() {
    let key = key_text() + "one + two == three\n";
    let mut solution = Solution::default()
        .with("old", [&key, "", "", "", ""])
        .with("new", ["", "", "", "", "one + two == three\n"]);
    for entries in [&mut solution.clean, &mut solution.main, &mut solution.now] {
        entries.remove(Path::new("old"));
    }
    solution.by_main.add(change("old", &key, ""));
    solution
        .edits
        .add(change("new", "", "one + two == three\n"));
    let found = solution.lacks_until(Instant::now() + FAR, Instant::now() + FAR);
    let found: Vec<_> = found.iter().map(|x| (&*x.path, &x.what)).collect();
    assert_eq!(found, [(Path::new("new"), &Missing::Content)]);
}

#[test]
fn a_changed_file_that_is_too_big_asks() {
    let mut solution = Solution::default().with("f", ["1\n", "1\n", "1\n", "1\n", "big"]);
    solution.edits.add(change("f", "1\n", "big"));
    assert_eq!(solution.found(Instant::now() + FAR), [Missing::Content]);
}

/// One commit can format a whole repo.
#[test]
fn many_changed_files_are_compared_in_time() {
    let mut solution = Solution::default();
    let count = 20_000;
    for file in 0..count {
        let path = format!("some/folder/with/a/name/{}/f{file}", file % 50);
        let (old, new) = (format!("line {file}\nold\n"), format!("line {file}\nnew\n"));
        solution = solution
            .with(&path, [&old, &new, &new, &new, &old])
            .lacking(&path, &old, &new);
        solution.by_main.add(change(&path, &old, &new));
        solution.edits.add(change(&path, &new, &old));
    }

    let found = solution.found(Instant::now() + PATIENCE);

    let lines = |what: &&Missing| matches!(what, Missing::Lines { .. });
    assert_eq!(found.iter().filter(lines).count(), count);
}

/// Nothing is silent, also if there is no time left to tell what was found.
#[test]
fn what_was_found_too_late_to_tell_takes_too_long() {
    let changed = Solution::default().with("f", ["1\n", "1\nm\n", "1\nm\n", "1\nm\n", "1\n"]);
    let changed = changed.lacking("f", "1\n", "1\nm\n");
    let found = changed.lacks_until(Instant::now() + FAR, Instant::now());
    let found: Vec<_> = found.into_iter().map(|change| change.what).collect();
    assert_eq!(found, [Missing::TooLong]);
}

/// Such as when both have given it another name. Our side has the line too, so it
/// looks as if only we had dropped it.
#[test]
fn a_line_of_both_sides_is_missed_without_a_mark_too() {
    let texts = ["1\nboth\n2\n", "1\nboth\n2\nm\n"];
    let solution = |now| {
        let texts = [texts[0], texts[1], texts[1], texts[1], now];
        let mut solution = Solution::default().with("f", texts);
        solution.conflicts.insert("f".into());
        solution.found(Instant::now() + FAR)
    };
    let missing = solution("1\n2\nm\n");
    let [Missing::Lines { places, .. }] = &missing[..] else {
        panic!("{missing:?}");
    };
    assert_eq!(places[0].added, ["both"]);
    assert_eq!(solution("1\nboth\nnew\n2\nm\n"), []);
}
