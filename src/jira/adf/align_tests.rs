use super::{align, between, landmarks, longest};

fn pairs(old: &str, new: &str) -> Vec<Option<usize>> {
    align(old.as_bytes(), new.as_bytes())
}

#[test]
fn the_start_and_the_end_come_first() {
    assert_eq!(pairs("aba", "xba"), [None, Some(1), Some(2)]);
    assert_eq!(pairs("aba", "abx"), [Some(0), Some(1), None]);
    assert_eq!(pairs("aa", "a"), [Some(0)]);
    assert_eq!(pairs("", "a"), [None]);
    assert_eq!(pairs("a", ""), []);
}

#[test]
fn equal_items_are_found_at_their_place() {
    assert_eq!(
        pairs("aaaaa", "xayaa"),
        [None, Some(1), None, Some(3), Some(4)]
    );
    // Moved and removed ones shift the others.
    assert_eq!(
        pairs("abcde", "xbdey"),
        [None, Some(1), Some(3), Some(4), None]
    );
}

#[test]
fn landmarks_divide_long_sequences() {
    let old: Vec<usize> = (0..3_000)
        .map(|at| if at % 3 == 0 { 0 } else { at })
        .collect();
    let mut new = old.clone();
    new[1] = 9_999;
    new.remove(1_500);
    new.insert(2_500, 0);
    new.push(8_888);
    let found = align(&old, &new);
    let kept = found.iter().flatten().count();
    assert!(kept >= old.len() - 3, "{kept}");
    for (at, old_at) in found.iter().enumerate() {
        assert!(old_at.is_none_or(|old_at| old[old_at] == new[at]));
    }
    let known: Vec<_> = found.iter().flatten().collect();
    assert!(known.is_sorted());
}

#[test]
fn landmarks_are_the_longest_row() {
    let old = [1, 2, 3, 4, 5, 6, 6];
    let new = [5, 1, 2, 6, 4, 3];
    let found = landmarks(&old, &new);
    assert_eq!(found.len(), longest(&old, &new).len());
    assert_eq!(found[..2], [(0, 1), (1, 2)]);
}

#[test]
fn leftovers_are_paired_between_their_neighbors() {
    let known = [Some(0), None, None, Some(3), None];
    let old_left = [false, true, false, false];
    let new_left = [false, true, true, false, true];
    assert_eq!(
        between(&known, &old_left, &new_left),
        [None, Some(1), None, None, None]
    );
}
