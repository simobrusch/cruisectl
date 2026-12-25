<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo-on-dark.svg">
    <img src="assets/logo-on-light.svg" alt="cruisectl" width="400">
  </picture>
</h1>

cruisectl is a terminal UI for issues and pull requests, with a harness for coding agents that is still being built.

Use cruisectl to:

- Move, rank and plan issues on a board and in a backlog
- Write and edit issues, comment and log time
- Start and complete sprints
- Look at pull requests and their changes
- Follow pipeline runs, see why a job failed and read its log
- Open several shells side by side, which keep running in the background

![The board of the demo, with made-up issues](assets/demo.png)

The picture shows the demo, which has made-up data and agents.

cruisectl is in early development. It works with Jira Cloud, and [in part](docs/guide.md#pull-requests-and-their-stories) with GitHub. Everything on GitHub and most changes in Jira have only been tested against mock servers so far. The focus is on functionality for now, and the look comes later. The [roadmap](#roadmap) shows what is planned.

## Agent harness

**Agents can't work on issues yet.** The harness is meant to run them like a small factory: you queue issues from your backlog, and each one becomes a pull request that was checked before your team sees it.

1. cruisectl checks whether an issue is clear enough, and asks you if something is missing.
2. An agent plans the change, writes the code and tests it. Several agents can work at once, each on its own branch and in its own folder.
3. cruisectl runs the tests itself and opens a draft pull request.
4. The pipelines run, and a second agent that didn't write the code reviews it. The first agent fixes what they find. After a few rounds, cruisectl asks you.
5. You check the result and decide whether it goes to your team. Agents never merge.

Agents run in a sandbox. They can't read your home folder or your SSH keys, and they reach only their own AI service and the servers you allow. Every issue has a limit for time and cost. You can pause an agent, or take over in its terminal.

The sandbox, the separate branches and folders, and a check for deleted or skipped tests are in the code. They aren't connected to the rest of cruisectl yet, and haven't been used with a real agent.

## Install

You need Linux, Rust 1.89 or newer and a C compiler.

```
cargo install --locked --git https://github.com/simobrusch/cruisectl
```

To try it with made-up data, without a login, run:

```
cruisectl --demo
```

With [Nix](https://nixos.org), you can try it without installing it:

```
nix run github:simobrusch/cruisectl -- --demo
```

## Docs

- [Setup](docs/setup.md): connect Jira and GitHub
- [Guide](docs/guide.md): issues, sprints, pull requests and terminals
- [Reference](docs/reference.md): keys, commands, settings and files

## Roadmap

| | Works today | Planned |
|---|---|---|
| Issues | Jira Cloud | GitHub Issues, GitLab Issues, Linear |
| Pull requests and pipelines | GitHub, [in part](docs/guide.md#pull-requests-and-their-stories) | GitLab |
| Coding agents | None | Claude Code, GitHub Copilot CLI, OpenCode, Codex, Gemini, local models |
| Systems | Linux | macOS |

## Contributing

See the [contributing guide](CONTRIBUTING.md) and the [code of conduct](CODE_OF_CONDUCT.md). Report security problems [in private](SECURITY.md).

## License

[Apache 2.0](LICENSE)

cruisectl is an independent project. It is not affiliated with or endorsed by the makers of the services and agents named here. Their names are trademarks of their owners.
