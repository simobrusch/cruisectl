# Contributing

Thank you for helping. cruisectl is in early development, so please open an issue before you start on a larger change.

By taking part you agree to the [code of conduct](CODE_OF_CONDUCT.md). Please report security problems [in private](SECURITY.md).

## Build and test

You need [rustup](https://rustup.rs) and a C compiler. rustup installs the Rust version of this repository by itself.

```
cargo run -- --demo
cargo test
cargo clippy --all-targets -- -D warnings
cargo fmt
```

New behavior needs a test.

## Quality gates

Install [just](https://just.systems) and run these before you open a PR:

```
just check
just coverage
```

With Nix, `nix develop` opens a shell that has all the tools for this.

`just check` covers the format, Clippy, the oldest supported Rust version, tests, dependencies, spelling and secrets. If a tool is missing, it tells you how to install it. `just coverage` runs the tests again and fails if they reach less than 90 % of the lines. `just` lists the single checks, such as `just lint`.

The tests for agents run in a sandbox. They need Linux, bubblewrap 0.8 or newer, and Perl, and are skipped where the sandbox doesn't work. `just sandbox` tells you whether it does.

GitHub runs the same recipes. It also makes a release build, checks the workflows and scans the code with CodeQL.

## AI tools

Use them if you like. Read, understand and test every line before you open the PR: you are responsible for it.

## Branches

`<type>/<short-description>`, with lowercase letters, digits and hyphens only:

```
feat/sprint-board
fix/login-crash
```

GitHub rejects other branch names in this repository. In your fork you can name branches as you like.

## Pull requests

PRs are squash-merged and the title becomes the commit message on `main`, so it has to follow [Conventional Commits](https://www.conventionalcommits.org/):

```
feat(board): add sprint view
fix: handle an empty backlog
feat(config)!: rename the config file
```

- Types: `feat`, `fix`, `chore`, `docs`, `refactor`, `test`, `ci`, `build`, `perf`, `style`, `revert`
- The scope is optional; `!` marks a breaking change
- The subject starts with a lowercase letter; only updates of dependencies, `build(deps): Bump ...`, may differ

Keep a PR to one change, and fill in the template. Open it as a draft while you are still working on it.

`main` only changes through pull requests with passing checks and resolved comments.

## License

cruisectl is licensed under [Apache 2.0](LICENSE). Contributions are too, unless you clearly say otherwise.
