# The quality gates. CI runs the same recipes.

set shell := ["bash", "-euo", "pipefail", "-c"]

rust_version := `sed -n 's/^rust-version = "\(.*\)"$/\1/p' Cargo.toml`

# List the recipes
default:
    @just --list

# Run every gate that needs no GitHub
check: format lint minimum-rust test dependencies spelling secrets

# Check the format; `cargo fmt` fixes it
format:
    cargo fmt --check

# Run Clippy, with warnings as errors
lint:
    cargo clippy --locked --all-targets -- -D warnings

# Build with the oldest Rust version that Cargo.toml promises
minimum-rust: (need "rustup" "https://rustup.rs")
    cargo +{{ rust_version }} check --locked --all-targets

# Build the program as it is released
release-build:
    cargo build --release --locked

# Nextest leaves out the examples in doc comments, so Cargo runs those.

# Run the tests
test: (need "cargo-nextest" "cargo install --locked cargo-nextest")
    cargo nextest run --locked --no-tests=fail
    cargo test --doc --locked

# Tests stop the program at some of its steps. This stops it at every one, which
# takes a few minutes.

# Let the program crash at each step of a commit, a merge and an undo
crashes: (need "cargo-nextest" "cargo install --locked cargo-nextest")
    cargo nextest run --locked --no-tests=fail --run-ignored only -E 'test(/git::tests::crashes::/)'

# With `CI` set, the tests for agents fail without a sandbox instead of being
# skipped. This says why before they run.

# Show the version of bubblewrap and run a tiny sandbox
sandbox: (need "bwrap" "the package bubblewrap")
    bwrap --version
    bwrap --unshare-user --unshare-pid --disable-userns --ro-bind / / --proc /proc --dev /dev true \
        || { echo "bubblewrap can't make a sandbox here. On Ubuntu, AppArmor may forbid it: see kernel.apparmor_restrict_unprivileged_userns."; exit 1; }

# Some tests kill the engine, which can leave a half-written profile;
# `--failure-mode all` skips it. Lost data only lowers the coverage.
# Nextest runs each test in a process of its own. In a shared one, a test that
# starts a program holds the locked files of the others for a moment.

# Run the tests and measure how many lines they reach
coverage: (need "cargo-llvm-cov" "cargo install --locked cargo-llvm-cov") (need "cargo-nextest" "cargo install --locked cargo-nextest")
    cargo llvm-cov nextest --locked --no-tests=fail --failure-mode all --fail-under-lines 90 --ignore-filename-regex 'src/main\.rs$'

# If cargo-machete cannot read a manifest, it only prints that and is content.

# Look for security holes, unsuitable licenses and unused dependencies
dependencies: (need "cargo-deny" "cargo install --locked cargo-deny") (need "cargo-machete" "cargo install --locked cargo-machete")
    cargo deny --locked check
    cargo machete 2>&1 | tee -a /dev/stderr | { ! grep "error when handling" >/dev/null; }

# Check the spelling; `typos --write-changes` fixes it
spelling: (need "typos" "cargo install --locked typos-cli")
    typos

# Gitleaks is content with an empty or shortened history, so both are checked.

# Look for secrets in the whole Git history
secrets: (need "gitleaks" "https://github.com/gitleaks/gitleaks#installing")
    @[ "$(git rev-parse --is-shallow-repository)" = false ] || { echo "This clone lacks older commits. Get them with: git fetch --unshallow"; exit 1; }
    gitleaks git --no-banner --no-color --redact --verbose 2>&1 | tee -a /dev/stderr | grep -E '\b[1-9][0-9]* commits scanned' >/dev/null

[private]
need tool install:
    @command -v {{ tool }} >/dev/null || { echo "{{ tool }} is missing. To install it: {{ install }}"; exit 1; }
