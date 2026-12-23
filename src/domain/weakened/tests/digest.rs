use crate::domain::weakened::digest::Digest;

#[test]
fn where_a_part_ends_counts() {
    let hex = |a: &[u8], b: &[u8]| Digest::default().with(a).with(b).hex();
    assert_ne!(hex(b"ab", b"c"), hex(b"a", b"bc"));
    assert_ne!(hex(b"ab", b""), hex(b"", b"ab"));
}
