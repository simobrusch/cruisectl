//! Counts the steps of a check, so that a test can see whether they grow faster
//! than the files. A clock would depend on the computer.

#[cfg(test)]
thread_local! {
    static STEPS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// Notes some steps. Only tests count them.
#[cfg(test)]
pub(super) fn add(steps: usize) {
    // Millions of steps, so it looks for them only once.
    STEPS.with(|all| all.set(all.get() + steps));
}

#[cfg(not(test))]
pub(super) const fn add(_steps: usize) {}

/// The steps since the last call.
#[cfg(test)]
pub(super) fn take() -> usize {
    STEPS.take()
}
