//! An answer for the old login that is ready in the same moment as a new login.

use std::sync::atomic::AtomicUsize;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::{Mutex, OnceLock};

use async_trait::async_trait;
use jiff::{SignedDuration, Timestamp};

use super::login::other_site;
use super::*;
use crate::domain::StoryDetails;
use crate::domain::samples::account;
use crate::ports::{
    AccountNow, Ask, Current, Fetched, Jira, Ports, RankMove, Refusal, SprintMove, Unplanned,
};

/// During its first fetch the user logs in or out. Then it wants a pause.
struct Crossing {
    account: Mutex<AccountNow>,
    engine: OnceLock<Engine>,
    is_logout: bool,
    fetches: AtomicUsize,
}

#[async_trait]
impl Jira for Crossing {
    async fn fetch(&self, _: &Ask) -> Result<Fetched, PortError> {
        if self.fetches.fetch_add(1, SeqCst) > 0 {
            return Err(PortError::Offline);
        }
        let engine = self.engine.get().expect("an engine");
        if self.is_logout {
            engine.logged_out(Service::Jira);
        } else {
            *self.account.lock().expect("lock") = AccountNow::Known(other_site());
            engine.login_changed(Service::Jira);
        }
        let until = Timestamp::now() + SignedDuration::from_secs(600);
        Err(PortError::Busy { until })
    }

    async fn details(&self, _: &StoryKey, _: Option<u64>) -> Result<StoryDetails, PortError> {
        Err(PortError::Offline)
    }

    async fn move_story(&self, _: &StatusMove) -> Result<Status, PortError> {
        Err(PortError::Offline)
    }

    async fn rank(&self, _: &RankMove) -> Result<(), PortError> {
        Err(PortError::Offline)
    }

    async fn set_sprint(&self, _: &SprintMove) -> Result<Vec<Refusal>, Unplanned> {
        Err(PortError::Offline.into())
    }

    fn current(&self) -> Current {
        Current {
            account: self.account.lock().expect("lock").clone(),
            jira: None,
        }
    }
}

/// Many rounds, since a wrong order can still be right by chance.
#[tokio::test(start_paused = true)]
async fn a_pause_for_the_old_login_never_holds_up_the_new_one() {
    for round in 0..60 {
        let dir = tempfile::tempdir().expect("temp dir");
        let jira = Arc::new(Crossing {
            account: Mutex::new(AccountNow::Known(account())),
            engine: OnceLock::new(),
            is_logout: round % 2 == 0,
            fetches: AtomicUsize::new(0),
        });
        let ports = Ports {
            jira: jira.clone(),
            ..Fake::new().ports()
        };
        let engine = Engine::with_pause(ports, open_store(&dir), false, Duration::ZERO);
        assert!(jira.engine.set(engine.clone()).is_ok());

        engine.sync().await;
        assert!(engine.subscribe().borrow().pauses.is_empty());
        engine.sync().await;

        assert_eq!(jira.fetches.load(SeqCst), 2, "round {round}");
    }
}
