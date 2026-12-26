//! How much work the files of a commit may take. An agent writes them, so they could be
//! made to keep the engine busy. It is counted in steps and not in time, so that the
//! same files always have the same answer.
//!
//! Once it is spent, nothing new begins: no other name, no other place of one and no
//! other file. What has begun comes to its end, so a file can take a little more. A file
//! whose brackets don't fit is only split into words. That isn't counted, and takes less
//! than a tenth of a second for the largest one.

/// For one file. The largest file of cruisectl itself takes about a hundredth.
const OF_FILE: usize = 100_000_000;
/// For all files of a commit. Those of cruisectl take less than a twentieth.
const OF_COMMIT: usize = 2_000_000_000;

#[derive(Debug)]
pub(crate) struct Budget {
    left: usize,
    of_file: usize,
}

impl Default for Budget {
    fn default() -> Self {
        Self {
            left: OF_COMMIT,
            of_file: OF_FILE,
        }
    }
}

impl Budget {
    #[cfg(test)]
    pub(crate) fn of(left: usize, of_file: usize) -> Self {
        Self { left, of_file }
    }

    /// How many steps the next file may take.
    pub(super) fn next(&self) -> usize {
        self.left.min(self.of_file)
    }

    pub(super) fn take(&mut self, steps: usize) {
        self.left = self.left.saturating_sub(steps);
    }
}
