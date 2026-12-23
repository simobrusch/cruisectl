use super::*;

#[test]
fn the_same_address_keeps_its_number() {
    let mut links = Links::default();
    let first = links.number("https://example.com/1").expect("a number");
    let second = links.number("https://example.com/2").expect("a number");

    assert_ne!(first, second);
    assert_eq!(links.number("https://example.com/1"), Some(first));
    assert_eq!(links.address(second), Some("https://example.com/2"));
    assert_eq!(links.address(99), None);
}

#[test]
fn the_oldest_addresses_go_when_there_are_too_many() {
    let mut links = Links::default();
    let first = links.number("https://example.com/first").expect("a number");
    let numbers: Vec<_> = (0..5_000)
        .map(|index| {
            links
                .number(&format!("https://{index:0>1000}"))
                .expect("a number")
        })
        .collect();

    assert!(links.bytes <= MAX_BYTES);
    assert_eq!(links.addresses.len(), links.numbers.len());
    assert_eq!(links.address(first), None);
    let last = format!("https://{:0>1000}", 4_999);
    assert_eq!(links.address(numbers[4_999]), Some(last.as_str()));
}

#[test]
fn a_number_is_never_used_again() {
    let mut links = Links::default();
    let old = links.number("https://example.com/1").expect("a number");

    links.forget_all();

    assert_eq!((links.address(old), links.bytes), (None, 0));
    assert_ne!(links.number("https://example.com/2"), Some(old));
    links.first = u32::MAX;
    assert_eq!(links.number("https://example.com/3"), None);
}

#[test]
fn only_new_addresses_are_sent_and_only_used_ones_are_kept() {
    let addresses = |list: &[(u32, &str)]| {
        let list = list
            .iter()
            .map(|(number, text)| (*number, (*text).to_owned()));
        Addresses(list.collect())
    };
    let row = |link| Row {
        runs: vec![crate::terminal::Run {
            link: Some(link),
            ..Default::default()
        }],
        wraps: false,
    };
    let old = addresses(&[(1, "a"), (2, "b"), (3, "c")]);
    let new = addresses(&[(0, "z"), (2, "b"), (3, "x")]);

    let sent = new.missing_in(&old);

    assert_eq!(sent, addresses(&[(0, "z"), (3, "x")]));
    let mut kept = old;
    kept.update(sent, &[row(3), row(0), row(2)]);
    assert_eq!(kept, new);
    assert!(!kept.is_empty());
}
