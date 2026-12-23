use crate::domain::weakened::names::{declared, is_folder_of_tests, is_of_tests, parts};

#[test]
fn names_have_parts() {
    assert_eq!(parts("PayITCase"), ["Pay", "IT", "Case"]);
    assert_eq!(parts("pay_test-now"), ["pay", "test", "now"]);
    assert_eq!(parts("ITEM"), ["ITEM"]);
    assert!(is_of_tests("integrationTest") && is_of_tests("tests"));
    assert!(!is_of_tests("latest") && !is_of_tests("Attestation"));
    assert!(is_folder_of_tests("testutil") && !is_folder_of_tests("testimonials"));
}

#[test]
fn a_line_can_declare_something() {
    let cases = [
        ("pub fn pay ( sum : u8 ) {", Some("pay")),
        ("func ( s * Suite ) Pay ( ) {", Some("Pay")),
        ("public List < A > pay ( ) {", Some("pay")),
        ("return pay ( 2 ) ;", None),
        ("pay ( 2 ) ;", None),
        ("let a = 1 ;", None),
    ];
    for (line, name) in cases {
        assert_eq!(declared(line), name, "{line}");
    }
}
