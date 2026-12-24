//! Two changes in a row, while the lists still show what was before both.

use super::together::{Together, backlog};
use super::*;
use crate::domain::Action;
use crate::protocol::ActionOutcome::Done;

const LISTS: [Option<u64>; 3] = [Some(1), Some(2), None];

#[derive(Clone, Copy, Debug, PartialEq)]
enum Kind {
    Status,
    Rank,
    Sprint,
    Backlog,
    Undo,
}

use Kind::{Backlog, Rank, Sprint, Status as Move, Undo};

impl Together {
    fn really(&self) -> [Vec<String>; 3] {
        LISTS.map(|list| {
            self.fake.edit(|data| {
                let issues = data.issues.iter().filter(|x| x.sprint == list);
                issues.map(|x| x.key.clone()).collect()
            })
        })
    }

    /// Says if the board differs from what Jira really has.
    fn compare(&self, when: &str) -> Result<(), String> {
        let (shown, really) = (LISTS.map(|list| self.shown(list)), self.really());
        if shown == really {
            return Ok(());
        }
        Err(format!("{when}: shown {shown:?}, really {really:?}"))
    }

    fn action(&self, kind: Kind, number: u64) -> Action {
        let mut lists = LISTS.into_iter().map(|list| self.shown(list));
        let key = key(number);
        let list = lists.find(|list| list.contains(&key.0)).expect("a list");
        match kind {
            Move => {
                let is_new = self.status(number) == "To Do";
                let to = if is_new { "2" } else { "1" };
                Action::move_story(key, StatusId(to.into()))
            }
            Rank => {
                let first = list.first().filter(|x| **x != key.0);
                let before = first.map(|x| StoryKey(x.clone()));
                Action::Rank { key, before }
            }
            Sprint | Backlog => Action::SetSprint {
                keys: vec![key],
                sprint: (kind == Sprint).then_some(2),
            },
            Undo => self.latest_undo(),
        }
    }

    /// Right after a story came into another list, that can still have it at
    /// its old rank. This looks like a change of someone else, so ranking it
    /// has to wait until the list knows more.
    async fn make(&self, kind: Kind, number: u64, when: &str) -> Result<bool, String> {
        let mut outcome = self.act(self.action(kind, number)).await;
        let text = format!("{outcome:?}");
        let has_waited = text.contains("lists don't agree about");
        if has_waited {
            self.fake.edit(|data| {
                data.writes.lags = false;
                data.lagging = None;
            });
            self.after(3).await;
            self.compare(&format!("{when}, refused"))?;
            // What an undo couldn't take back is up to the user.
            let is_partly = text.contains("Only partly undone");
            let kind = if is_partly { Rank } else { kind };
            outcome = self.act(self.action(kind, number)).await;
        }
        if !matches!(outcome, Done(_)) {
            return Err(format!("{when}: {outcome:?}"));
        }
        self.compare(when)?;
        // All that happens within the time that the board keeps our order.
        for _ in 0..2 {
            self.after(3).await;
            self.compare(&format!("{when}, later"))?;
        }
        Ok(has_waited)
    }
}

/// Makes both changes and takes them back.
/// Returns whether one of them had to wait.
async fn make_both(
    (first, one): (Kind, u64),
    (second, other): (Kind, u64),
) -> Result<bool, String> {
    let t = Together::with(data()).await;
    t.fake.edit(|data| data.writes.lags = true);
    let before = t.really();
    let mut has_waited = t.make(first, one, "first").await?;
    let middle = t.fake.edit(|data| data.issues.clone());
    has_waited |= t.make(second, other, "second").await?;
    if !has_waited {
        // The lists know the first change by now, but not the second one.
        t.fake.edit(|data| data.lagging = Some(middle));
        t.after(3).await;
        // Taken back, a story is where the old lists had it. This confirms the
        // undo, so the change shows once more for a moment.
        if second != Undo || first == Move {
            t.compare("halfway")?;
        }
    }
    if second != Undo {
        has_waited |= t.make(Undo, other, "undo").await?;
        has_waited |= t.make(Undo, one, "undo both").await?;
    }
    if t.really() == before {
        return Ok(has_waited);
    }
    Err(format!("after undo: {:?}", t.really()))
}

fn data() -> Data {
    let mut data = backlog();
    data.add(8, Some(1));
    data.add(9, Some(2));
    data
}

#[tokio::test(start_paused = true)]
async fn the_second_change_builds_on_the_first_one() {
    let (mut problems, mut waited) = (Vec::new(), Vec::new());
    for first in [Move, Rank, Sprint, Backlog] {
        for second in [Move, Rank, Sprint, Backlog, Undo] {
            let leaves = [first, second].contains(&Backlog);
            let one = if leaves { 1 } else { 6 };
            for other in if leaves { [1, 2] } else { [6, 5] } {
                // A story that is there already doesn't go there again.
                if first == second && one == other && [Sprint, Backlog].contains(&first) {
                    continue;
                }
                let name = format!("{first:?} {one}, {second:?} {other}");
                match make_both((first, one), (second, other)).await {
                    Ok(true) => waited.push(name),
                    Ok(false) => {}
                    Err(why) => problems.push(format!("{name}: {why}")),
                }
            }
        }
    }
    assert!(problems.is_empty(), "{problems:#?}");
    let after_a_plan = [
        "Sprint 6, Rank 6",
        "Backlog 1, Status 1",
        "Backlog 1, Status 2",
        "Backlog 1, Rank 1",
        "Backlog 1, Rank 2",
        "Backlog 1, Sprint 1",
        "Backlog 1, Sprint 2",
        "Backlog 1, Backlog 2",
    ];
    assert_eq!(waited, after_a_plan);
}
