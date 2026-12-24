use fastrand::Rng;

use super::*;
use crate::domain::{fixtures, samples};

const FOLDERS: [&str; 6] = ["api", "api 1", "api 1 1", "api 2", "web", "web 1"];

fn whole_names(names: &Names, snapshot: &Snapshot) -> BTreeMap<Uuid, String> {
    let shells = snapshot.shells.iter();
    let name = |shell: &Shell| names.with_number(shell.id, &of_shell(shell));
    shells.map(|shell| (shell.id, name(shell))).collect()
}

/// Shells come and go in any order.
#[test]
fn no_two_sessions_have_the_same_name_and_a_number_stays() {
    for seed in 0..200 {
        let rng = &mut Rng::with_seed(seed);
        let mut snapshot = fixtures::snapshot();
        snapshot.sessions.clear();
        snapshot.shells.clear();
        let kept = (0..4).map(|id| (Uuid::from_u128(id), rng.usize(0..3)));
        let mut names = Names::with(kept.collect());
        let mut before = BTreeMap::new();
        for id in 0..25 {
            let shell = Shell {
                id: Uuid::from_u128(id),
                folder: format!("/work/{}", rng.choice(FOLDERS).expect("a folder")).into(),
                ..samples::shell()
            };
            snapshot.shells.push(shell);
            if rng.bool() {
                let gone = rng.usize(0..snapshot.shells.len());
                snapshot.shells.remove(gone);
            }
            names.follow(&snapshot);

            let now = whole_names(&names, &snapshot);
            let different: BTreeSet<&String> = now.values().collect();
            assert_eq!(different.len(), now.len(), "seed {seed}: {now:?}");
            let numbers = names.numbers();
            for (id, number) in &before {
                let is_there = now.contains_key(id);
                assert!(!is_there || numbers.get(id) == Some(number), "seed {seed}");
            }
            before = numbers;
        }
    }
}
