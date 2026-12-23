# Guide for coding agents

Read [CONTRIBUTING.md](CONTRIBUTING.md) first: it has the build, the quality gates, branch names and PR titles. This file only has what the code doesn't show at once.

## How it fits together

One program, two processes. The engine in the background owns all state and talks to Jira. The UI only draws and sends actions, so closing it stops nothing.

| Folder | What it does |
|---|---|
| `src/domain` | Types and rules. No I/O, no clock |
| `src/engine` | Syncs, applies actions and undoes them |
| `src/protocol` | Messages between the UI and the engine |
| `src/store` | The database: a cache and the action log |
| `src/ports` | What we need from Jira, GitHub and agents, as traits |
| `src/jira`, `src/github` | The services behind these traits |
| `src/pty`, `src/terminal` | Programs in terminals, and their screens |
| `src/ui` | Screens, keys and mouse |
| `src/demo` | The made-up sprint of `--demo` |

## Rules

- Text from Jira, GitHub, Git or an agent is untrusted. Pass it through `src/clean.rs` before it reaches the terminal, and never run it.
- A token never gets into a file, a log, an error or `Debug`. See `src/secrets.rs`.
- Before a change in Jira, check that nobody else changed the same thing. If that isn't clear, change nothing and say so.
- Never show something we couldn't read as empty or as fine.
- If a message between the UI and the engine changes, raise `PROTOCOL`.
- Never change a released migration, add a new one. Old entries of the action log must stay readable.
- Every action works with a key and with the mouse. Keys are in `src/ui/actions.rs`; a test compares them with the README.
- Messages for users are short, plain and say what to do next.

## Tests

- Write the test first and see it fail. Its name says what happens: `a_change_happens_only_once`.
- Run a part with `cargo nextest run <name>`, and `just check` at the end.
- Tests never talk to the real Jira or GitHub, never start a real AI program, and never touch the user's settings or keyring.
- Screens have snapshots. Look at every changed one before you accept it with `cargo insta review`.
- Don't weaken a test or silence a lint to get a green check.

## Try it

`cargo run -- --demo` needs no account. `cargo run -- stop --demo` ends its engine. Leave the user's own engine alone.

## Leave out

- Plans, notes and reports about your work
- Comments that tell what changed. Say why the code is as it is.
- Real names, email addresses, company data and private paths, also in test data
