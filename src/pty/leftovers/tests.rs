use std::process::{Child, Command};

use super::super::tests::fake::Other;
use super::*;

fn sleeper(value: &str) -> Other {
    let mut sleep = Command::new("sleep");
    sleep.arg("1000").env(VARIABLE, value);
    let one = Other(sleep.spawn().expect("should start"));
    // It has the variable once it is another program than this one.
    while engine_of(number(&one.0))
        != value
            .split_once(' ')
            .and_then(|(_, name)| Engine::named(name))
    {
        thread::yield_now();
    }
    one
}

fn number(child: &Child) -> i32 {
    child.id().try_into().expect("a number")
}

fn us() -> Engine {
    Engine::of(std::process::id().try_into().expect("a number")).expect("we run")
}

/// Only looks at ours: others may belong to tests that run at the same time.
fn is_left(one: &Other) -> bool {
    left().iter().any(|left| left.id == number(&one.0))
}

fn started_by(engine: &Engine) -> Other {
    sleeper(&format!("made-up {}", engine.name()))
}

#[test]
fn what_a_living_engine_started_stays() {
    assert!(!is_left(&sleeper(&mark())));
}

#[test]
fn what_an_ended_engine_started_is_left() {
    let mut engine = Command::new("sleep").arg("1000").spawn().expect("sleep");
    let name = Engine::of(number(&engine)).expect("it runs");
    let one = started_by(&name);
    assert!(!is_left(&one));

    engine.kill().expect("should kill");
    // As long as nobody has asked how it ended, its number is taken.
    while Process::of(Pid::from_raw(name.id).expect("a number")).is_some() {
        thread::yield_now();
    }
    assert_eq!(name.life(&us()), Life::Unknown);
    assert!(!is_left(&one));

    engine.wait().expect("should end");
    assert!(is_left(&one));
}

/// The number was given to another process, here to this one.
#[test]
fn a_later_process_with_the_same_number_is_not_the_engine() {
    let engine = Engine { start: 1, ..us() };
    assert!(is_left(&started_by(&engine)));
}

#[test]
fn an_engine_that_counts_differently_is_left_alone() {
    let spaces = "pid:[1]time:[1]".into();
    let engine = Engine {
        start: 1,
        spaces,
        ..us()
    };
    assert_eq!(engine.life(&us()), Life::Unknown);
    assert!(!is_left(&started_by(&engine)));
}

#[test]
fn a_value_that_is_not_ours_means_nothing() {
    let name = Engine { start: 1, ..us() }.name();
    let (short, _) = name.rsplit_once(' ').expect("three words");
    for value in [
        "",
        "another",
        short,
        &format!("a -{name}"),
        &format!("a {name} b"),
        &format!("a {short}"),
    ] {
        assert!(!is_left(&sleeper(value)), "{value}");
    }
}
