//! A hash of several texts. The files come from an agent, so it must not be
//! able to make two changes with one ID, and a simple hash would allow that.

use sha2::{Digest as _, Sha256};

#[derive(Clone, Default)]
pub(super) struct Digest(Sha256);

impl Digest {
    /// Adds a part. Its length comes first, so `ab` and `c` differ from `a` and
    /// `bc`.
    pub(super) fn with(self, part: &[u8]) -> Self {
        let length = u64::try_from(part.len()).unwrap_or(u64::MAX);
        Self(self.0.chain_update(length.to_be_bytes()).chain_update(part))
    }

    pub(super) fn finish(self) -> [u8; 32] {
        self.0.finalize().into()
    }

    pub(super) fn hex(self) -> String {
        const DIGITS: &[u8; 16] = b"0123456789abcdef";
        let digit = |four: u8| char::from(DIGITS[usize::from(four)]);
        let digits = |byte: u8| [digit(byte >> 4), digit(byte & 15)];
        self.finish().into_iter().flat_map(digits).collect()
    }
}
