use super::*;

fn line(stage: Stage) -> LogEntry {
    let label = Label {
        what: "move to Done".into(),
        target: Some("PAY-142".into()),
        done: String::new(),
    };
    LogEntry {
        id: Some(Uuid::new_v4()),
        stage,
        ..entry(&label, None)
    }
}

#[test]
fn the_log_gets_short_again_after_many_actions_at_once() {
    let mut log = ActionLog::default();
    let running: Vec<_> = (0..MAX_LINES + 5).map(|_| line(Stage::Sent)).collect();
    for entry in &running {
        log.add(entry.clone());
    }
    assert_eq!(log.lines().len(), running.len(), "none is cut off");
    for entry in &running[..10] {
        let id = entry.id.expect("an ID");
        log.finish(id, finished(entry.clone(), "ok"));
    }

    log.add(line(Stage::Sent));

    assert_eq!(log.lines().len(), MAX_LINES);
    let still_running = |line: &&LogEntry| line.stage == Stage::Sent;
    assert_eq!(log.lines().iter().filter(still_running).count(), 96);
}
