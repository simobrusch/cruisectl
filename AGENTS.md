# Guide for coding agents

## Commands

```
cargo run -- --demo          # try it, without an account
cargo run -- stop --demo     # end the engine of the demo
cargo nextest run <name>     # run some tests
just lint                    # run Clippy
cargo fmt                    # format the code
just check                   # every gate, before you finish
```

Branch names, PR titles and the other gates are in [CONTRIBUTING.md](CONTRIBUTING.md).

## How it fits together

One program, two processes. The engine in the background owns all state and talks to Jira. The UI only draws and sends actions, so closing it stops nothing.

| Folder | What it does |
|---|---|
| `src/domain` | Types and rules. No I/O, no clock |
| `src/engine` | Syncs, applies actions and undoes them |
| `src/protocol` | Messages between the UI and the engine |
| `src/store` | The database: a cache and the action log |
| `src/story_draft` | Templates, and drafts of new stories, changes of stories, comments and logged time, on disk until Jira has them |
| `src/ports` | What we need from Jira, GitHub and agents, as traits |
| `src/jira`, `src/github` | The services behind these traits |
| `src/http` | What the clients of Jira and GitHub share |
| `src/git` | A branch and a work folder for each story |
| `src/agent` | Lets a coding agent do one step of a story by itself, in the sandbox |
| `src/pty`, `src/terminal` | Programs in terminals, and their screens |
| `src/ui` | Screens, keys and mouse |
| `src/demo` | The made-up sprint of `--demo` |

## Rules

- Text from Jira, GitHub, Git or an agent is untrusted. Pass it through `src/clean.rs` before it reaches the terminal, and never run it.
- A token never gets into a file, a log, an error or `Debug`. See `src/secrets.rs`.
- Before a change in Jira, check that nobody else changed the same thing. If that isn't clear, change nothing and say so.
- Never show something we couldn't read as empty or as fine.
- Every action works with a key and with the mouse.
- Messages for users are short, plain and say what to do next.

## Easy to get wrong

- The engine keeps running after the UI closes. Stop it before you try a new build.
- If a message between the UI and the engine changes, raise `PROTOCOL`.
- Never change an existing migration, add a new one. Old entries of the action log must stay readable.
- Keys are in `src/ui/actions.rs`, and a test compares `docs/reference.md` and `docs/guide.md` with them.
- The README stays short. Details for users go into `docs/`.
- The ruleset on `main` knows the CI jobs by name. Don't rename them, and add a new one to the `needs` of Quality gate.
- After changes to committing, merging or undoing in `src/git`, run `just crashes`. The usual tests only crash at some of the steps.
- Without bubblewrap, the tests for agents are skipped, not failed. `just sandbox` tells you whether it works.

## Tests

- Write the test first and see it fail. Its name says what happens: `a_change_happens_only_once`.
- Tests never talk to the real Jira or GitHub, never start a real AI program, and never touch the user's settings, keyring or running engine.
- Screens have snapshots. Look at every changed one before you accept it with `cargo insta review`.
- Don't weaken a test or silence a lint to get a green check.

## Leave out

- Plans, notes and reports about your work
- Comments that tell what changed. Say why the code is as it is.
- Real names, email addresses, company data and private paths, also in test data
