use super::*;

fn at(second: i64) -> Timestamp {
    Timestamp::from_second(second).expect("a time")
}

fn report(id: &str, status: Reported, message: &str) -> Report {
    Report {
        id: id.into(),
        status,
        message: message.into(),
    }
}

const QUIET: i64 = 5;
const STALLED: i64 = 600;

fn new() -> Status {
    Status::new(Patience::default(), at(0))
}

#[test]
fn without_a_report_it_runs_and_says_since_when_it_is_quiet() {
    let mut status = new();
    status.wrote(at(100));

    let state = |second| status.state(at(second));
    assert_eq!(
        state(99 + QUIET),
        SessionState::Running { quiet_since: None }
    );
    let quiet = SessionState::Running {
        quiet_since: Some(at(100)),
    };
    assert_eq!(state(100 + QUIET), quiet);
}

#[test]
fn a_report_only_decides_between_working_and_waiting() {
    let cases = [
        (Reported::Working, None),
        (Reported::Blocked(Blocked::Unknown), Some(Wants::Unknown)),
        (
            Reported::Blocked(Blocked::Permission),
            Some(Wants::Permission),
        ),
        (Reported::Blocked(Blocked::Question), Some(Wants::Answer)),
        (Reported::Blocked(Blocked::Login), Some(Wants::Login)),
        (Reported::Idle, Some(Wants::Turn)),
        (Reported::Done, Some(Wants::Turn)),
        (Reported::Error, Some(Wants::Turn)),
    ];
    for (reported, wants) in cases {
        let mut status = new();
        status.reported(report("", reported, "text"), at(0));

        let expected = wants.map_or(SessionState::Working, |wants| waiting(wants, "text"));
        assert_eq!(status.state(at(1)), expected, "{reported:?}");
    }
}

#[test]
fn a_question_of_one_part_counts_before_the_work_of_another() {
    let mut status = new();
    let asks = Reported::Blocked(Blocked::Question);
    status.reported(report("a", Reported::Working, ""), at(0));
    status.reported(report("b/c", asks, "Which?"), at(0));
    assert_eq!(status.state(at(1)), waiting(Wants::Answer, "Which?"));

    status.reported(report("b", Reported::Clear, ""), at(1));
    assert_eq!(status.state(at(1)), SessionState::Working);

    status.reported(report("", Reported::Clear, ""), at(1));
    assert_eq!(
        status.state(at(1)),
        SessionState::Running { quiet_since: None }
    );
}

#[test]
fn after_typing_only_the_next_report_counts() {
    let mut status = new();
    let asks = || report("", Reported::Blocked(Blocked::Permission), "May I?");
    status.reported(asks(), at(0));

    status.typed(at(1));
    assert_eq!(
        status.state(at(1)),
        SessionState::Running { quiet_since: None }
    );

    status.reported(asks(), at(2));
    assert_eq!(status.state(at(2)), waiting(Wants::Permission, "May I?"));
}

#[test]
fn typing_does_not_end_the_work() {
    let mut status = new();
    status.reported(report("", Reported::Working, ""), at(0));

    status.typed(at(1));

    assert_eq!(status.state(at(1)), SessionState::Working);
}

#[test]
fn output_alone_is_no_news() {
    let mut status = new();
    status.wrote(at(STALLED - 1));

    assert_eq!(status.silent_since(at(STALLED - 1)), None);
    assert_eq!(status.silent_since(at(STALLED)), Some(at(0)));
    status.has_news(at(STALLED));
    assert_eq!(status.silent_since(at(STALLED + 1)), None);
}

#[test]
fn news_end_a_stall() {
    let mut status = new();
    status.reported(report("", Reported::Working, ""), at(0));
    status.stalled();
    assert_eq!(status.state(at(STALLED)), SessionState::Stalled);

    status.has_news(at(STALLED + 1));

    assert_eq!(status.state(at(STALLED + 1)), SessionState::Working);
}

#[test]
fn whoever_waits_for_the_user_never_stalls() {
    let mut status = new();
    status.reported(report("", Reported::Idle, ""), at(0));

    assert_eq!(status.silent_since(at(10 * STALLED)), None);
}

#[test]
fn a_clock_that_is_set_back_makes_nothing_old() {
    let status = Status::new(Patience::default(), at(1000));

    assert_eq!(status.silent_since(at(0)), None);
    assert_eq!(
        status.state(at(0)),
        SessionState::Running { quiet_since: None }
    );
}

#[test]
fn a_flood_of_parts_stays_small() {
    let mut status = new();
    for number in 0..10_000 {
        status.reported(report(&number.to_string(), Reported::Idle, ""), at(0));
    }

    assert_eq!(status.parts.len(), MAX_PARTS);
    status.reported(report("0", Reported::Working, ""), at(0));
    assert_eq!(status.state(at(0)), SessionState::Working);
}

#[test]
fn only_another_report_is_news() {
    let mut status = new();
    let works = |message| report("", Reported::Working, message);
    status.reported(works("Building"), at(0));

    status.reported(works("Building"), at(STALLED - 1));
    assert_eq!(status.silent_since(at(STALLED)), Some(at(0)));
    status.stalled();
    status.reported(works("Building"), at(STALLED));
    assert_eq!(status.state(at(STALLED)), SessionState::Stalled);

    status.reported(works("Testing"), at(STALLED + 1));
    assert_eq!(status.state(at(STALLED + 1)), SessionState::Working);
    assert_eq!(status.silent_since(at(STALLED + 2)), None);
}

#[test]
fn a_report_that_clears_nothing_is_no_news() {
    let mut status = new();
    status.reported(report("a", Reported::Working, ""), at(0));

    status.reported(report("b", Reported::Clear, ""), at(STALLED - 1));
    assert_eq!(status.silent_since(at(STALLED)), Some(at(0)));

    status.reported(report("a", Reported::Clear, ""), at(STALLED));
    assert_eq!(status.silent_since(at(STALLED + 1)), None);
}

#[test]
fn with_too_many_files_it_never_stalls_but_says_since_when_nothing_came() {
    let mut status = new();
    status.reported(report("", Reported::Working, ""), at(0));
    assert_eq!(status.unwatched_since(), None);

    status.unwatched();
    assert_eq!(status.state(at(STALLED)), SessionState::Working);
    assert_eq!(status.unwatched_since(), Some(at(0)));

    status.has_news(at(STALLED));
    assert_eq!(status.unwatched_since(), None);
}

#[test]
fn after_a_sleep_of_the_computer_the_time_starts_anew() {
    let mut status = new();
    status.slept(at(10 * STALLED));

    assert_eq!(status.silent_since(at(11 * STALLED - 1)), None);
    assert_eq!(
        status.silent_since(at(11 * STALLED)),
        Some(at(10 * STALLED))
    );

    status.stalled();
    status.slept(at(20 * STALLED));
    assert_eq!(status.state(at(20 * STALLED)), SessionState::Stalled);
}
