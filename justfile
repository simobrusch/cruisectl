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

# Run the tests
test: (need "cargo-nextest" "cargo install --locked cargo-nextest")
    cargo nextest run --locked --no-tests=fail

# Some tests kill the engine, which can leave a half-written profile;
# `--failure-mode all` skips it. Lost data only lowers the coverage.

# Run the tests and measure how many lines they reach
coverage: (need "cargo-llvm-cov" "cargo install --locked cargo-llvm-cov")
    cargo llvm-cov --locked --failure-mode all --fail-under-lines 90 --ignore-filename-regex 'src/main\.rs$'

# Look for security holes, unsuitable licenses and unused dependencies
dependencies: (need "cargo-deny" "cargo install --locked cargo-deny") (need "cargo-machete" "cargo install --locked cargo-machete")
    cargo deny --locked check
    cargo machete

# Check the spelling; `typos --write-changes` fixes it
spelling: (need "typos" "cargo install --locked typos-cli")
    typos

# Gitleaks is content with an empty history, so its count is checked too.

# Look for secrets in the whole Git history
secrets: (need "gitleaks" "https://github.com/gitleaks/gitleaks#installing")
    gitleaks git --no-banner --no-color --redact --verbose 2>&1 | tee -a /dev/stderr | grep -E '\b[1-9][0-9]* commits scanned' >/dev/null

[private]
need tool install:
    @command -v {{ tool }} >/dev/null || { echo "{{ tool }} is missing. To install it: {{ install }}"; exit 1; }
