use std::any::type_name;

use super::*;
use crate::domain::samples::{deeds, subjects};
use crate::github::fake::{Data, Fake};
use crate::github::tests::start;

const ALEX: &str = "101";

async fn cloud() -> (Fake, GitHubCloud) {
    let data = Data::default().person("ghp_made-up-by-alex", 101, "alex");
    let (fake, client) = start(data).await;
    (fake, GitHubCloud::new(client, Watched::default()))
}

/// Each of these would compile no more if a type that only reads could change
/// something: its own method goes before that of the trait, and has other
/// arguments.
#[test]
fn reading_code_cannot_reach_the_hands() {
    trait CantChange {
        fn send(&self) -> &'static str {
            type_name::<Self>()
        }
        fn change(&self) -> &'static str {
            type_name::<Self>()
        }
        fn make(&self) -> &'static str {
            type_name::<Self>()
        }
    }
    impl CantChange for Reader {}
    impl CantChange for dyn GitHub + '_ {}

    // Two of these fit if the port for reading is also one for deeds.
    trait OnlyReads<T> {
        fn holds() {}
    }
    struct Acts;
    impl<T: ?Sized> OnlyReads<()> for T {}
    impl<T: ?Sized + GitHubHands> OnlyReads<Acts> for T {}

    fn check(reader: &Reader, port: &dyn GitHub) -> [&'static str; 6] {
        [
            reader.send(),
            reader.change(),
            reader.make(),
            port.send(),
            port.change(),
            port.make(),
        ]
    }
    let _: fn(&Reader, &dyn GitHub) -> [&'static str; 6] = check;

    <dyn GitHub as OnlyReads<_>>::holds();
    <Reader as OnlyReads<_>>::holds();
}

#[tokio::test(start_paused = true)]
async fn what_is_not_built_yet_says_so_and_asks_nothing() {
    let (fake, cloud) = cloud().await;
    let before = fake.seen().len();
    let expected = PortError::NotSent("This is not available yet.".into());

    let is_built = |at: &Subject| {
        matches!(
            at,
            Subject::Changes(_)
                | Subject::Talk(_)
                | Subject::Failure { .. }
                | Subject::Log { .. }
                | Subject::Workflows { .. }
                | Subject::Inputs { .. }
                | Subject::Deployments { .. }
        )
    };
    for at in subjects().into_iter().filter(|at| !is_built(at)) {
        assert_eq!(cloud.look(&at).await, Err(expected.clone()), "{at:?}");
    }
    let is_built = |deed: &Deed| {
        matches!(
            deed,
            Deed::Rerun { .. }
                | Deed::Cancel { .. }
                | Deed::Start { .. }
                | Deed::Deploy { .. }
                | Deed::Comment { .. }
                | Deed::Reply { .. }
                | Deed::Resolve { .. }
        )
    };
    for deed in deeds().into_iter().filter(|deed| !is_built(deed)) {
        let here = matches!(
            deed,
            Deed::Link { .. }
                | Deed::ForgetLink { .. }
                | Deed::Answer { .. }
                | Deed::ForgetAnswer { .. }
        );
        let made = cloud.make(ALEX, &deed).await;
        let found = cloud.find_out(ALEX, &deed, &Sent::default()).await;
        if here {
            let stays =
                PortError::NotSent("This stays on your computer and is nothing for GitHub.".into());
            assert_eq!((made, found), (Err(stays.clone()), Err(stays)));
        } else {
            assert_eq!(made, Err(expected.clone()), "{deed:?}");
            assert_eq!(found, Err(expected.clone()), "{deed:?}");
        }
    }

    assert_eq!(fake.seen().len(), before);
}

/// Somebody else would find nothing, which proves nothing.
#[tokio::test(start_paused = true)]
async fn nobody_looks_for_the_deed_of_somebody_else() {
    let (_fake, cloud) = cloud().await;

    let found = cloud.find_out("102", &deeds()[3], &Sent::default()).await;

    let Err(PortError::Login { problem, text }) = found else {
        panic!("another answer: {found:?}");
    };
    assert!(text.contains("somebody else"), "{text}");
    assert!(!problem.is_refused(), "the login of now is a good one");
}

#[test]
fn only_a_lost_answer_leaves_open_what_happened() {
    let text = || "Because.".to_string();
    let all = [
        (Failed::Offline, true),
        (Failed::NoAnswer(text()), false),
        (Failed::NotSent(text()), true),
        (Failed::Login(text()), true),
        (Failed::Sso { link: None }, true),
        (Failed::MissingRight { needs: text() }, true),
        (Failed::NotFound, true),
        (
            Failed::Limit {
                until: Timestamp::UNIX_EPOCH,
            },
            true,
        ),
        (Failed::Conflict(text()), true),
        (Failed::Refused(text()), true),
        (Failed::Unreadable(text()), false),
    ];
    for (failed, is_certain) in all {
        let is_login = matches!(failed, Failed::Login(_));
        let is_limit = matches!(failed, Failed::Limit { .. });
        let error = of_change(failed.clone());
        let is_open = matches!(error, PortError::NoAnswer(_) | PortError::Other(_));
        assert_eq!(!is_open, is_certain, "{failed:?}");
        // Only these two stop everything.
        assert_eq!(error.closes_service(), is_login || is_limit, "{failed:?}");
        if !is_limit {
            assert_eq!(error.to_string(), failed.to_string());
        }
    }
}

#[test]
fn without_a_time_a_look_proves_nothing() {
    let missing = || Found::NotMade(None);
    let known = Sent {
        since: Some(Timestamp::UNIX_EPOCH),
        id: None,
    };
    for deed in deeds() {
        assert_eq!(as_far_as_known(missing(), &deed, &known), missing());
        let expected = if deed.is_sought_by_time() {
            Found::Unclear
        } else {
            missing()
        };
        let found = as_far_as_known(missing(), &deed, &Sent::default());
        assert_eq!(found, expected, "{deed:?}");
        let made = Found::Made(Made::Done);
        assert_eq!(as_far_as_known(made.clone(), &deed, &known), made);
        let expected = if deed.is_sought_by_time() {
            Found::Unclear
        } else {
            made.clone()
        };
        assert_eq!(as_far_as_known(made, &deed, &Sent::default()), expected);
    }
}
