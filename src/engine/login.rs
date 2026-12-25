//! What a new login or another account means for the engine.
//!
//! Every login has a number. A fetch that began under an older one is not
//! waited for, and its answer is dropped. Calls to Jira hold on to the login
//! that counted when the engine decided to make them, so nothing that is about
//! one account ever goes to another.

use std::collections::HashMap;
use std::mem;
use std::sync::Arc;

use tokio::sync::watch;

use super::core::Engine;
use super::order::Orders;
use super::recent::Recent;
use super::state::State;
use super::sync::Feed;
use super::text::{ACCOUNT_CHANGED, ACCOUNT_CHANGED_MEANWHILE};
use crate::cli::Service;
use crate::domain::{JiraAccount, LogEntry};
use crate::ports::{AccountNow, Fetched, Jira, PortError};
use crate::protocol::ActionOutcome;
use crate::store::Copies;

/// Whose data the state holds.
#[derive(Default)]
pub struct Whose {
    /// `None` also if nobody knows it.
    pub account: Option<JiraAccount>,
    /// Whether the user has logged out or changed the account, so not even the
    /// copies from before an upgrade may stay.
    pub left_for_good: bool,
    /// How the changes ended that ran when the account changed, until their
    /// callers ask.
    ended: HashMap<u64, ActionOutcome>,
}

impl State {
    /// Whether the data belongs to someone else. Who can't be told is nobody
    /// else: a typing mistake in the settings must not empty the board.
    pub fn is_foreign(&self, now: &AccountNow) -> bool {
        match now {
            AccountNow::Unknown => false,
            AccountNow::Nobody => self.whose.account.is_some(),
            AccountNow::Known(account) => self.whose.account.as_ref() != Some(account),
        }
    }

    /// Whether another person logged in with the same settings.
    fn is_of_other_person(&self, answer: &Result<Fetched, PortError>) -> bool {
        let data = answer.as_ref().ok().and_then(|x| x.data.as_ref());
        let me = &self.board.me.id;
        !me.is_empty() && data.is_some_and(|data| data.me.id != *me)
    }

    /// Ends all changes and forgets everything from Jira. Only the log stays. A
    /// board of an unknown account, such as after an upgrade, is no proof that
    /// the user has left it, unless `for_good` says so.
    pub fn change_account(&mut self, now: Option<JiraAccount>, for_good: bool) {
        self.end_changes();
        self.empty_board();
        self.questions.clear();
        self.settled.clear();
        self.orders = Orders::default();
        self.recent = Recent::default();
        self.undo.clear();
        self.edits.undo.clear();
        let is_another = self.whose.account.is_some() && now.is_some();
        self.whose.left_for_good |= for_good || (is_another && self.whose.account != now);
        self.whose.account = now;
        self.delete_board(if self.whose.left_for_good {
            Copies::Delete
        } else {
            Copies::KeepLog
        });
        self.save_board();
    }

    fn end_changes(&mut self) {
        let waiting = mem::take(&mut self.wishes);
        self.end_unsent(waiting, |_| ACCOUNT_CHANGED.into());
        for change in mem::take(&mut self.changes) {
            let why = if change.is_untouched() {
                ACCOUNT_CHANGED
            } else {
                ACCOUNT_CHANGED_MEANWHILE
            };
            self.log_end(change.id, &change.label, why);
            let outcome = ActionOutcome::Failed(why.into());
            self.whose.ended.insert(change.id, outcome);
        }
    }

    /// How the change ended, if that was because the account changed. The
    /// caller hears it only once.
    pub fn ended(&mut self, id: u64) -> Option<ActionOutcome> {
        self.whose.ended.remove(&id)
    }

    /// The log for the user. Only other sites than the one of now are named.
    pub fn shown_log(&self) -> Vec<LogEntry> {
        let site = self.whose.account.as_ref().map(|account| &account.site);
        let shown = |entry: &LogEntry| LogEntry {
            site: entry.site.clone().filter(|other| Some(other) != site),
            ..entry.clone()
        };
        self.log.lines().iter().map(shown).collect()
    }
}

impl Engine {
    /// The login for a call to Jira. Before anyone uses it, all that belongs to
    /// another account goes. Takes the locked state, so that this and the
    /// decision to call are one step.
    pub(super) fn jira_now(&self, state: &mut State) -> Arc<dyn Jira> {
        let jira = &self.ports().jira;
        let now = jira.current();
        if state.is_foreign(&now.account) && !state.stop.is_on {
            self.start_over(state, now.account.known(), false);
        }
        now.jira.unwrap_or_else(|| jira.clone())
    }

    fn start_over(&self, state: &mut State, account: Option<JiraAccount>, for_good: bool) {
        state.change_account(account, for_good);
        self.sources().forget_account(Feed::Jira);
        self.count_login();
        self.publish(state);
    }

    /// From here on, answers to older questions are dropped. Call this only
    /// with the state locked.
    fn count_login(&self) {
        self.logins().send_modify(|number| *number += 1);
    }

    /// The user logged in or out while the engine runs. If the account is still
    /// the same, its data and the changes stay.
    pub(super) fn login_changed(&self, service: Service) {
        match service {
            Service::Jira => self.jira_login_changed(),
            Service::Github => self.github_login_changed(&mut self.lock()),
        }
    }

    fn jira_login_changed(&self) {
        let mut state = self.lock();
        self.ports().jira.login_changed();
        self.count_login();
        self.jira_now(&mut state);
    }

    /// Whoever is logged in now, only an answer of GitHub can tell.
    fn github_login_changed(&self, state: &mut State) {
        self.ports().github.login_changed();
        self.github_logins().send_modify(|number| *number += 1);
        state.github.login_changed();
    }

    /// The user logged out, so nothing of the account may stay.
    pub(super) fn logged_out(&self, service: Service) {
        match service {
            Service::Jira => {
                self.jira_login_changed();
                let mut state = self.lock();
                if !state.stop.is_on {
                    let account = state.whose.account.clone();
                    self.start_over(&mut state, account, true);
                }
            }
            Service::Github => {
                let mut state = self.lock();
                self.github_login_changed(&mut state);
                if !state.stop.is_on {
                    self.sources().forget_account(Feed::GitHub);
                    state.empty_github();
                    self.publish(&mut state);
                }
            }
        }
    }

    /// The user wants a sync now.
    pub(super) fn try_login_again(&self) {
        self.ports().jira.try_login_again();
        self.ports().github.try_login_again();
    }

    /// Takes the answer of a fetch, unless there was a new login since. Returns
    /// whether it did.
    pub(super) fn take_jira(&self, login: u64, answer: Result<Fetched, PortError>) -> bool {
        let mut state = self.lock();
        if state.stop.is_on || *self.logins().borrow() != login {
            return false;
        }
        if state.is_of_other_person(&answer) {
            let account = state.whose.account.clone();
            state.change_account(account, true);
            self.count_login();
        }
        state.take_jira(answer);
        self.publish_news(&mut state);
        true
    }

    /// Returns once another login than this one counts.
    pub(super) async fn until_other_login(&self, login: u64) {
        until_other(self.logins(), login).await;
    }

    pub(super) async fn until_other_github_login(&self, login: u64) {
        until_other(self.github_logins(), login).await;
    }

    /// Returns once the change has ended because the account changed.
    pub(super) async fn until_account_changed(&self, id: u64) -> ActionOutcome {
        let mut logins = self.logins().subscribe();
        loop {
            if let Some(outcome) = self.lock().ended(id) {
                return outcome;
            }
            if logins.changed().await.is_err() {
                // The same as above.
                std::future::pending::<()>().await;
            }
        }
    }
}

async fn until_other(logins: &watch::Sender<u64>, login: u64) {
    let mut logins = logins.subscribe();
    // An error would mean that the engine is gone, but the caller holds it.
    let _ = logins.wait_for(|now| *now != login).await;
}
