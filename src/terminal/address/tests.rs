use super::*;

#[test]
fn an_address_has_only_ascii() {
    for (text, expected) in [
        (
            "https://example.com/a;b?c=d#e",
            "https://example.com/a;b?c=d#e",
        ),
        ("HTTP://Example.com", "http://example.com/"),
        ("https://exämple.com/", "https://xn--exmple-cua.com/"),
        // The first letter is Cyrillic.
        ("https://\u{430}pple.com/", "https://xn--pple-43d.com/"),
        (
            "https://example.com/Zürich",
            "https://example.com/Z%C3%BCrich",
        ),
        (
            "https://example.com/\"<a>",
            "https://example.com/%22%3Ca%3E",
        ),
    ] {
        assert_eq!(web(text).as_deref(), Some(expected));
    }
}

#[test]
fn what_is_not_clear_is_no_address() {
    for text in [
        "",
        "https://",
        "https:example.com",
        "file:///etc/passwd",
        "javascript:alert(1)//://",
        r"https://a.example\@b.example",
        "https://a.example/\u{202e}moc",
        "https://a\u{200b}.example",
        "https://a.example/ b",
        "https://a.example/\u{85}",
        "https://a.example:99999999",
    ] {
        assert_eq!(web(text), None, "{text:?}");
    }
}

#[test]
fn the_host_is_the_one_that_is_opened() {
    let host = |address| link_host(address);

    assert_eq!(
        host("https://bank.example@other.example/bank.example").as_deref(),
        Some("other.example")
    );
    assert_eq!(host("http://a.example:80/").as_deref(), Some("a.example"));
    assert_eq!(
        host("http://a.example:81/").as_deref(),
        Some("a.example:81")
    );
    assert_eq!(host("http://[::1]:8080/").as_deref(), Some("[::1]:8080"));
    assert_eq!(host("text"), None);
}
