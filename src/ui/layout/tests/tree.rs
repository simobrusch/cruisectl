use super::*;

#[test]
fn a_split_in_the_same_direction_adds_a_sibling() {
    let node = row([(1, pane('a')), (1, pane('b'))]);
    let node = node.beside(id('b'), id('c'), Direction::Right);
    let expected = row([(2, pane('a')), (1, pane('b')), (1, pane('c'))]);
    assert_eq!(node, expected);
}

#[test]
fn a_split_in_the_other_direction_wraps_the_pane() {
    let node = row([(1, pane('a')), (3, pane('b'))]);
    let node = node.beside(id('b'), id('c'), Direction::Up);
    let inner = column([(1, pane('c')), (1, pane('b'))]);
    assert_eq!(node, row([(1, pane('a')), (3, inner)]));
}

#[test]
fn a_split_with_one_child_disappears() {
    let node = nested('a').root.without(id('c'));
    assert_eq!(node, Some(row([(1, pane('a')), (1, pane('b'))])));
    assert_eq!(pane('a').without(id('a')), None);
}

/// The merged children keep their part of the whole.
#[test]
fn a_split_inside_one_of_the_same_direction_disappears() {
    let inner = row([(1, pane('b')), (3, pane('c'))]);
    let middle = column([(1, inner), (1, pane('d'))]);
    let node = row([(1, pane('a')), (2, middle)]);
    let expected = row([(2, pane('a')), (1, pane('b')), (3, pane('c'))]);
    assert_eq!(node.without(id('d')), Some(expected));
}

#[test]
fn merging_the_largest_weights_does_not_overflow() {
    let most = Weight::MAX;
    let inner = row([(most, pane('b')), (most - 1, pane('c'))]);
    let middle = column([(1, inner), (1, pane('d'))]);
    let node = row([(1, pane('a')), (most, middle)]);
    let Some(Node::Split { children, .. }) = node.without(id('d')) else {
        panic!("a row is left");
    };
    let weights: Vec<_> = children.iter().map(|(weight, _)| *weight).collect();
    assert_eq!(weights[0], 1);
    assert!(
        weights[1] > most / 4 && weights[2] > most / 4,
        "{weights:?}"
    );
}

/// The numbers are those of Neovim: panes count only along the split.
#[test]
fn equal_counts_the_panes_side_by_side() {
    let node = nested('a').root;
    assert_eq!(node.equal(Flow::Row), node);
    let wide = row([(1, pane('b')), (1, pane('c'))]);
    let right = column([(1, wide.clone()), (1, pane('d'))]);
    let node = row([(1, pane('a')), (1, right.clone())]);
    let expected = row([(1, pane('a')), (2, right)]);
    assert_eq!(node.equal(Flow::Row), expected);
}
