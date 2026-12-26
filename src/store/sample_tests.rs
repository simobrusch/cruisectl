//! Guards the format of the saved rows between versions.
//!
//! There is one sample for each version of the database, with the rows that it
//! wrote. Rows may be added to a sample, but never changed.

use serde_json::{Value, json};
use uuid::Uuid;

use super::works::tests::{notes, saved_ready, saved_works, step_lines, work_id};
use super::*;
use crate::domain::samples::*;
use crate::domain::work::WorkId;
use crate::domain::*;

const SAMPLES: [&str; 10] = [
    include_str!("sample_v1.json"),
    include_str!("sample_v2.json"),
    include_str!("sample_v3.json"),
    include_str!("sample_v4.json"),
    include_str!("sample_v5.json"),
    include_str!("sample_v6.json"),
    include_str!("sample_v7.json"),
    include_str!("sample_v8.json"),
    include_str!("sample_v9.json"),
    include_str!("sample_v10.json"),
];

const WHAT_TO_DO: &str = "Rows from an earlier version can no longer be read. \
    Give a new field #[serde(default)], and keep the names of old fields and \
    variants. If that is not possible for a type in the cache, add a migration \
    as described in src/store/mod.rs. The action log is never emptied, \
    so its types must always read old rows.";

const LACKS_ROWS: &str = "The sample of the newest version needs every row that this \
    version writes. Add the new ones at the end of the same kind.";

const NO_SAMPLE: &str = "Each version of the database needs a sample. Save this \
    as src/store/sample_v{}.json and add it to SAMPLES:";

fn board() -> Meta {
    Meta {
        columns: vec![
            column("To Do", &["To Do"]),
            column("Closed", &["Done", "Released"]),
        ],
        me: alex(),
        // As in rows that do not say so yet.
        board: BoardKind::Sprints,
        synced_at: Some(at(7)),
        account: Some(account()),
    }
}

/// Older versions knew no stages, and then no sites.
fn log_of(version: usize) -> Vec<LogEntry> {
    let sent = (version > 2).then(sent_entry);
    let elsewhere = (version > 3).then(entry_elsewhere);
    log().into_iter().chain(sent).chain(elsewhere).collect()
}

/// A sample of the rows that this version writes.
fn current() -> Value {
    json!({
        "story": stories(),
        "repo": repos(),
        "github_me": [alex()],
        "pr": prs(),
        "run": runs(),
        "session": sessions(),
        "sprint": [sprint()],
        "meta": [board()],
        "account": [account()],
        "pr_link": links(),
        "remark_answer": answers(),
        "review_draft": drafts(),
        "deed": saved_deeds(),
        "action_log": log_of(SAMPLES.len()),
        "own_session": saved_sessions(),
        "work": saved_works().iter().map(|saved| json!({
            "work": saved.work,
            "beside": saved.beside,
        })).collect::<Vec<_>>(),
        "work_step": step_lines(),
        "work_note": notes(),
        "ready": saved_ready(),
        "queue": queue(),
    })
}

fn queue() -> [WorkId; 2] {
    [2, 1].map(work_id)
}

/// The first one is as older versions saved it: its notes know only their lines.
fn drafts() -> [ReviewDraft; 2] {
    let new = review_draft();
    let mut old = ReviewDraft {
        lost: Vec::new(),
        ..review_draft()
    };
    for note in &mut old.lines {
        *note = LineRemark {
            id: Uuid::nil(),
            code: String::new(),
            near: None,
            written_at: None,
            ..note.clone()
        };
    }
    let pr = PrId {
        number: 13,
        ..pr_id()
    };
    [old, ReviewDraft { pr, ..new }]
}

fn links() -> [PrLink; 2] {
    [Some(key()), None].map(|story| PrLink { pr: pr_id(), story })
}

/// Every deed, and every state.
pub(super) fn saved_deeds() -> Vec<SavedDeed> {
    let states = [
        DeedState::OnItsWay,
        DeedState::Unclear,
        DeedState::Taken,
        DeedState::Made,
        DeedState::NotMade,
    ];
    let saved = |(number, deed): (usize, Deed)| SavedDeed {
        id: DeedId(format!("{number:02}")),
        me: Some(alex().id),
        name: Some(alex().name),
        notes: Vec::new(),
        deed: deed.without_text(),
        what: "GitHub: comment".into(),
        target: "shop/pay#12".into(),
        sent_at: at(5),
        first_sent_at: at(3),
        since: (number > 0).then(|| at(4)),
        given: (number > 0).then(|| "77".into()),
        is_given_earlier: number > 1,
        state: states[number % states.len()],
        state_at: at(6),
    };
    // Older versions kept neither the target of a merge nor the notes of a review.
    let without_base = |mut deed: Deed| {
        if let Deed::Merge { base, .. } = &mut deed {
            base.clear();
        }
        deed
    };
    // The rows of a sample never change, so later ones come at the end.
    let is_later = |deed: &Deed| matches!(deed, Deed::Retitle { .. });
    let (later, deeds): (Vec<Deed>, Vec<Deed>) = deeds().into_iter().partition(is_later);
    let old = deeds.clone().into_iter().map(without_base);
    let is_new = |deed: &Deed| matches!(deed, Deed::Merge { .. } | Deed::Review { .. });
    let count = deeds.len();
    let new = deeds.into_iter().filter(is_new).map(|deed| SavedDeed {
        notes: match &deed {
            Deed::Review { lines, .. } => lines.iter().map(LineRemark::as_sent).collect(),
            _ => Vec::new(),
        },
        ..saved((count, deed))
    });
    let new = (0..).zip(new).map(|(index, deed)| SavedDeed {
        id: DeedId(format!("new {index}")),
        ..deed
    });
    let old = old.enumerate().map(saved);
    let later = later.into_iter().map(|deed| SavedDeed {
        id: DeedId("retitle".into()),
        ..saved((count, deed))
    });
    old.chain(new).chain(later).collect()
}

fn answers() -> [RemarkAnswer; 5] {
    let fixed = Answered::Fixed {
        commit: sha(),
        in_branch: Some(true),
    };
    let rejected = Answered::Rejected("It is on purpose.".into());
    let answers = [
        (Answered::Resolved, None),
        (fixed, None),
        (rejected, None),
        (Answered::Seen, None),
        (Answered::Seen, Some(at(4))),
    ];
    answers.map(|(answer, edited)| RemarkAnswer {
        pr: pr_id(),
        remark: RemarkId("IC_1".into()),
        answer,
        at: at(5),
        edited,
    })
}

/// A database of this version with the rows of its sample.
fn database(path: &Path, version: usize, sample: &Value) {
    let store = Store::open_with(path, &MIGRATIONS[..version]).expect("open");
    for (kind, rows) in sample.as_object().expect("an object") {
        for (number, row) in rows.as_array().expect("rows").iter().enumerate() {
            let json = row.to_string();
            let id = match kind.as_str() {
                "meta" => "board".to_string(),
                _ => number.to_string(),
            };
            let inserted = match kind.as_str() {
                "action_log" => {
                    let sql = "INSERT INTO action_log (entry) VALUES (?1)";
                    store.conn.execute(sql, [json])
                }
                "own_session" => {
                    let sql = "INSERT INTO session (json) VALUES (?1)";
                    store.conn.execute(sql, [json])
                }
                "pr_link" => {
                    let sql = "INSERT INTO pr_links VALUES ('shop/pay', ?1, ?2)";
                    store.conn.execute(sql, [&id, &json])
                }
                "remark_answer" => {
                    let sql = "INSERT INTO remark_answers VALUES ('shop/pay', 12, ?1, ?2)";
                    store.conn.execute(sql, [&id, &json])
                }
                "review_draft" => {
                    let sql = "INSERT INTO review_drafts VALUES ('shop/pay', ?1, ?2)";
                    store.conn.execute(sql, [&id, &json])
                }
                "work" => {
                    let sql = "INSERT INTO works SELECT ?1 ->> '$.work.id',
                        ?1 ->> '$.work.story', ?1 ->> '$.work.repo', ?1 ->> '$.work.branch',
                        ?1 -> '$.work', ?1 -> '$.beside'";
                    store.conn.execute(sql, [json])
                }
                "work_step" => {
                    let sql = "INSERT INTO work_steps (work, step, part, json)
                        VALUES (?1, ?2, ?2, ?3)";
                    store
                        .conn
                        .execute(sql, [work_id(1).0.to_string(), id, json])
                }
                "work_note" => ["findings", "proofs", "accepted"]
                    .map(|table| {
                        let sql = format!("INSERT INTO {table} VALUES (?1, ?2, ?3)");
                        let work = work_id(1).0.to_string();
                        store.conn.execute(&sql, [&work, &id, &json])
                    })
                    .into_iter()
                    .collect::<Result<Vec<_>, _>>()
                    .map(|counts| counts.len()),
                "ready" => {
                    let sql = "INSERT INTO ready VALUES ('shop', ?1, ?2)";
                    store.conn.execute(sql, [&id, &json])
                }
                "queue" => {
                    let sql = "INSERT INTO queue (work) VALUES (?1 ->> '$')";
                    store.conn.execute(sql, [json])
                }
                "deed" => {
                    let id = &row["id"].as_str().expect("an ID");
                    let sql = "INSERT INTO deeds VALUES (?1, ?2)";
                    store.conn.execute(sql, [id, json.as_str()])
                }
                _ => {
                    let sql = "INSERT INTO cache (kind, id, json) VALUES (?1, ?2, ?3)";
                    store.conn.execute(sql, [kind, &id, &json])
                }
            };
            inserted.expect("insert");
        }
    }
}

/// The rows that one version wrote.
struct Sample {
    rows: Value,
    is_newest: bool,
}

impl Sample {
    /// Those of `all` that it has. Only older versions may lack some.
    fn known<'a, T>(&self, all: &'a [T], kind: &str) -> &'a [T] {
        let count = self.rows[kind].as_array().map_or(0, Vec::len);
        let is_right = !self.is_newest || count == all.len();
        assert!(is_right, "{kind}: {LACKS_ROWS}");
        &all[..count]
    }
}

/// A migration may have emptied the cache, which is only a copy. Otherwise all rows
/// of the sample have to be there.
fn assert_reads<T: Cached + PartialEq>(store: &Store, all: &[T], sample: &Sample) {
    let loaded = store.load::<T>().expect("load");
    let known = sample.known(all, T::KIND);
    let is_right = loaded.items == known || loaded.items.is_empty() && !sample.is_newest;
    assert!(
        loaded.problems.is_empty() && is_right,
        "{}: {WHAT_TO_DO}",
        T::KIND
    );
}

/// These are never emptied, so all rows of the sample have to be there.
fn assert_keeps<T: PartialEq>(loaded: &Result<Loaded<T>, StoreError>, known: &[T]) {
    let loaded = loaded.as_ref().expect("load");
    assert!(loaded.items == known, "{WHAT_TO_DO}");
}

#[test]
fn rows_of_every_version_can_be_read() {
    for (index, sample) in SAMPLES.iter().enumerate() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("data.db");
        let sample: Value = serde_json::from_str(sample).expect("JSON");
        database(&path, index + 1, &sample);

        let store = Store::open(&path).expect("upgrade");
        let sample = Sample {
            rows: sample,
            is_newest: index + 1 == SAMPLES.len(),
        };

        assert_reads(&store, &stories(), &sample);
        assert_reads(&store, &repos(), &sample);
        assert_reads(&store, &[alex()], &sample);
        assert_reads(&store, &prs(), &sample);
        assert_reads(&store, &runs(), &sample);
        assert_reads(&store, &sessions(), &sample);
        assert_reads(&store, &[sprint()], &sample);
        let meta = store.load_meta().expect(WHAT_TO_DO);
        assert!(meta.is_none_or(|meta| meta == board()), "{WHAT_TO_DO}");
        let own = store.load_sessions().expect("load");
        let expected = if index < 4 {
            Vec::new()
        } else {
            saved_sessions()
        };
        assert!(
            own.items == expected && own.problems.is_empty(),
            "{WHAT_TO_DO}"
        );
        let mut entries = store.recent_log(100).expect("log").items;
        entries.reverse();
        assert!(entries == log_of(index + 1), "action log: {WHAT_TO_DO}");
        assert_keeps(&store.links(), sample.known(&links(), "pr_link"));
        assert_keeps(&store.answers(), sample.known(&answers(), "remark_answer"));
        assert_keeps(&store.deeds(), sample.known(&saved_deeds(), "deed"));
        assert_keeps(&store.drafts(), sample.known(&drafts(), "review_draft"));
        assert_keeps(&store.works(), sample.known(&saved_works(), "work"));
        let steps = store.work_steps(work_id(1));
        assert_keeps(&steps, sample.known(&step_lines(), "work_step"));
        for kind in [NoteKind::Finding, NoteKind::Proof, NoteKind::Accepted] {
            let saved = store.notes(kind, work_id(1));
            assert_keeps(&saved, sample.known(&notes(), "work_note"));
        }
        let ready = store.ready_records();
        assert_keeps(&ready, sample.known(&saved_ready(), "ready"));
        assert_keeps(&store.queue(), sample.known(&queue(), "queue"));
    }
}

/// Older versions of the log stay readable whatever happens to the cache.
#[test]
fn old_log_entries_still_show() {
    for (index, sample) in SAMPLES.iter().enumerate() {
        let dir = tempfile::tempdir().expect("temp dir");
        let path = dir.path().join("data.db");
        let sample: Value = serde_json::from_str(sample).expect("JSON");
        database(&path, index + 1, &sample);

        let store = Store::open(&path).expect("upgrade");

        let log = store.recent_log(100).expect("log");
        let count = sample["action_log"].as_array().map(Vec::len);
        assert_eq!(Some(log.items.len()), count, "version {}", index + 1);
        assert_eq!(log.problems, Vec::<String>::new());
    }
}

#[test]
fn every_version_has_a_sample() {
    let text = serde_json::to_string_pretty(&current()).expect("JSON");
    let version = MIGRATIONS.len().to_string();
    let advice = NO_SAMPLE.replace("{}", &version);

    assert_eq!(SAMPLES.len(), MIGRATIONS.len(), "{advice}\n{text}");
}

#[test]
fn an_entry_of_an_unknown_actor_stays_in_the_log() {
    let (_dir, store) = tests::temp_store();
    for actor in [
        json!("Robot"),
        json!({"Robot": {"name": "r2"}}),
        json!(null),
    ] {
        let mut row = json!(log()[0]);
        row["actor"] = actor;
        let sql = "INSERT INTO action_log (entry) VALUES (?1)";
        store.conn.execute(sql, [row.to_string()]).expect("insert");
    }

    let loaded = store.recent_log(10).expect("log");

    let unknown = LogEntry {
        actor: Actor::Agent("Unknown".into()),
        ..log()[0].clone()
    };
    assert_eq!(loaded.items, vec![unknown; 3]);
    assert!(loaded.problems.is_empty());
}
