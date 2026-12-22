# cruisectl

A terminal UI for your sprint: Jira stories, GitHub pull requests, pipelines and coding agents in one place.

> **Early development.** The demo works, with a made-up sprint. Jira and GitHub are not connected yet, and coding agents cannot be started yet. Linux only.

## Try it

You need Rust 1.89 or newer and a C compiler.

```
cargo install --locked --git https://github.com/simobrusch/cruisectl
cruisectl --demo
```

The demo needs no login and no network. Type `:board`, move a card with `L`, and take it back with `u`. To see a refused change, go to `PAY-133` in the column In Review, with `l` twice and `j` once, and move it to Done with `L`. Quit with `:q`.

## Keys

The most important ones. Press `?` in cruisectl for all of them.

| Key | What it does |
|---|---|
| `h` or `Left` | Move left |
| `j` or `Down` | Move down |
| `k` or `Up` | Move up |
| `l` or `Right` | Move right |
| `gg` or `Home` | Go to the top |
| `G` or `End` | Go to the bottom |
| `Enter` | Open |
| `Esc` | Back |
| `/` | Filter or search |
| `H` | Card left |
| `L` | Card right |
| `J` | Rank down |
| `K` | Rank up |
| `u` | Undo |
| `:` | Type a command |
| `?` | All keys |

| Command | What it does |
|---|---|
| `:work` | What needs you, and what is next |
| `:board` | The board of the sprint |
| `:backlog` | The sprints and the backlog in order |
| `:pipelines` | Runs of GitHub Actions |
| `:agents` | Coding agents |
| `:log` | Everything you and your agents did |
| `:sync` | Get new data now |
| `:q` | Close cruisectl; the engine keeps running |
| `:shutdown` | Stop the engine |

### Your own keys

Add the keys to your settings file, `~/.config/cruisectl/default.toml`:

```toml
[keys]
half_down = ["ctrl+d", "space"]
undo = ["U"]
next_tab = ["g t"]
```

A key that you set replaces the default keys of that action. For a sequence, put a space between the keys. [This list](src/ui/actions.rs) has the names of all actions, such as `half_down`, with their default keys. The demo always uses the default keys.

## The engine

cruisectl starts a background process, the engine, which keeps running when you close the UI. To stop it, type `:shutdown` in the UI, or run:

```
cruisectl stop --demo
```

The engine of the demo also ends on its own, 10 minutes after you close the UI. The next demo then starts afresh. Without `--demo`, `cruisectl stop` stops the engine of your own data.

## Proxies

Requests to Jira will use the proxy in `HTTPS_PROXY` or `ALL_PROXY`. For a SOCKS proxy that should also look up names, write `socks5h://` instead of `socks5://`.

## Files

| What | Where |
|---|---|
| Settings | `~/.config/cruisectl/<profile>.toml` |
| Data and logs | `~/.local/share/cruisectl/<profile>/` |
| Socket of the engine | `$XDG_RUNTIME_DIR/cruisectl/<profile>/` |

The profile is `default` unless you choose one with `--profile`; the demo uses `demo`. To remove everything, stop the engine and delete these folders.

## The idea

Working on a story means switching between Jira, GitHub, CI logs and a terminal full of coding agents. cruisectl is meant to bring them together:

- **Sprint:** see your board and backlog, move stories and plan the sprint
- **Pull requests:** follow reviews and new comments, and reply to them
- **Pipelines:** watch GitHub Actions runs and jump to the lines that failed
- **Agents:** hand a story to a coding agent and follow its work, from the first commit to a clean draft PR

You stay in charge: agents work on their own branches, and merging is always up to you.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[Apache 2.0](LICENSE)

cruisectl is an independent project. It is not affiliated with or endorsed by Atlassian, GitHub or the makers of the coding agents. Jira, GitHub and other names are trademarks of their owners.
