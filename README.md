<h1>
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/logo-on-dark.svg">
    <img src="assets/logo-on-light.svg" alt="cruisectl" width="400">
  </picture>
</h1>

A terminal UI for Jira stories, GitHub pull requests, pipelines and coding agents in one place. You set the direction, the agents do the work.

> **Early development.** The demo works, with a made-up sprint. With your own Jira you can look at your board and backlog, move, rank and plan stories, and start and complete sprints. You can also open shells that keep running in the background. From GitHub, you see the open pull requests of your repos and what they change, and their pipeline runs, but no comments yet. There, cruisectl can so far only start, rerun and cancel workflows, and approve or reject deployments. Coding agents cannot be started yet either. Linux only.

## Try it

You need Rust 1.89 or newer and a C compiler.

```
cargo install --locked --git https://github.com/simobrusch/cruisectl
cruisectl --demo
```

With [Nix](https://nixos.org), you can try it without installing it:

```
nix run github:simobrusch/cruisectl -- --demo
```

The demo needs no login and no network. Type `:board`, move a card with `L`, and take it back with `u`. To see a refused change, go to `PAY-133` in the column In Review, with `l` twice and `j` once, and move it to Done with `L`. Quit with `:q`.

`:ai pay by invoice` shows how a story is written. The AI of the demo is made up.

## Connect Jira

You need a site in Jira Cloud, whose address ends with `.atlassian.net`, and an [API token](https://id.atlassian.com/manage-profile/security/api-tokens). Then run:

```
cruisectl setup
```

It asks for your site, your email, the token and your project, tests them, and finds your board. The token goes into the keyring of your system, never into a file. The rest goes into your settings:

```toml
[jira]
site = "example.atlassian.net"
email = "alex@example.com"
board = 42
```

The first start offers this too, but only once. If you have settings already, `cruisectl setup` only adds what is missing. To use a new token later, run `cruisectl login jira`; `cruisectl logout jira` removes it, and the saved board with it. A token belongs to the site and email it was saved for: if you change them in the settings, log in again.

A password manager can hand over the token:

```
password-manager show jira | cruisectl login jira --token-stdin
```

Without a keyring, put the token into the variable `CRUISECTL_JIRA_TOKEN`. The keyring goes first if it has a token for this account too. An engine that runs already only knows the variable if it was started with it; `cruisectl stop` ends it.

A normal token works without choosing any scopes. If you want a limited one, these are the scopes that [Atlassian's documentation](https://developer.atlassian.com/cloud/jira/software/scopes-for-oauth-2-3LO-and-forge-apps/) names for what cruisectl asks:

- `read:jira-user` and `read:jira-work`
- `read:board-scope:jira-software`, `read:board-scope.admin:jira-software` and `read:sprint:jira-software`
- `read:project:jira`, `read:issue-details:jira` and `read:jql:jira`

cruisectl reads the board, its sprints and its stories, your name, and what you may do in the project. It sends your token only to your site and to `api.atlassian.com`.

## Connect GitHub

If you use [gh](https://cli.github.com), the program of GitHub, and are logged in there, you need no token. Otherwise make a [classic token](https://github.com/settings/tokens) with the scopes `repo` and `read:org`, and run:

```
cruisectl login github
```

It tests the token and puts it into the keyring of your system. `--token-stdin` takes it from a password manager, as for Jira, and without a keyring there is the variable `CRUISECTL_GITHUB_TOKEN`.

cruisectl looks at the repos in your settings that are on GitHub. `cruisectl setup` says as whom you are connected and which of them it can't read. Nothing else has to be set, but this can be:

```toml
[github]
user = "alex" # refuse every other login
login = "own" # only your token, or "gh" for only the login of gh
ai_reviewers = ["review-helper"] # accounts that are an AI, beside all bots

[[repos]]
path = "~/work/pay"
github = "shop/pay" # if the remote of the folder is another repo
```

Without `login`, the login of gh comes first, and your token counts only if gh isn't installed or nobody is logged in there. For GitHub Enterprise Cloud with an address of its own, add `host = "example.ghe.com"`. A saved token belongs to the host it was saved for, and cruisectl sends it only to the API of that host.

Without `read:org`, cruisectl can't name a team that has to review. If you add a scope to a token later, type `:sync` once. A fine-grained token works too, but GitHub doesn't let it read checks, so cruisectl can't tell whether a pull request is clean. For the pipeline runs it needs the permission "Actions: read", and to start, rerun or cancel them "Actions: write".

`cruisectl logout github` removes the token, and the saved pull requests with it. A login of gh ends only with `gh auth logout`.

### Pull requests and their stories

The board shows the open pull requests of a story, and `:work` those that wait for you. For each repo, cruisectl reads at most 100.

A pull request belongs to the story whose key is in its branch, or else in its title. A key that is only in its text is a guess, marked with `?`. If that is wrong, select the pull request in `:work` or open it, and type `:link`. It offers the stories of your board, "No story", and later also to let the branch and the title decide again. This changes nothing on GitHub.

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
| `M` | Move to a sprint |
| `o` | Open in the browser |
| `R` | Read the story again |
| `w` | New story |
| `e` | Edit |
| `c` | Comment |
| `C` | Answer a comment |
| `E` | Edit your comment |
| `T` | Log time |
| `B` | Start or end a sprint |
| `S` | Open a shell |
| `a` | Approve or accept |
| `x` | Stop or reject |
| `r` | Run again |
| `u` | Undo |
| `:` | Type a command |
| `?` | All keys |

A number before a key repeats a move: `7j` goes down 7 times, and `7G` goes to line 7.

On the board, `/@lena` shows the cards of one person and `/@me` your own. More words after the name search in these cards.

In `:pipelines`, the same shows the runs of their pull requests. Words can name the repo, the workflow and the branch, such as `/api deploy main`.

On a run, `r` runs the failed jobs, all of them or a single one again, on the same commit as before, and `x` cancels it. `:run` starts a workflow and asks for what it needs.

On a run that waits for an approval, `a` approves and `x` rejects it. You see the commit, who started the run and who may approve, and to approve you type the name of the environment.

In a story, `Enter` also opens the link in the selected row, and `Esc` then goes back to the story before.

On a failed run in the Checks tab, `Enter` shows why it failed, with the lines of the log around the message. `Enter` again shows the whole log of the step, where `/` searches. Of a run that isn't over yet, you see the steps that are done.

| Command | What it does |
|---|---|
| `:work` | What needs you, and what is next |
| `:board` | The board of the sprint, or the whole board if it has no sprints |
| `:backlog` | The sprints and the backlog in order |
| `:pipelines` | Runs of GitHub Actions |
| `:agents` | Coding agents and shells |
| `:shell` | Open a shell |
| `:run` | Start a workflow of GitHub Actions |
| `:new` | Write a new story |
| `:log-time` | Log time on the story |
| `:unsent` | Comments and time that Jira doesn't have yet, and comments to check |
| `:ai` | Let an AI write a story from the words behind it, or suggest the next ones |
| `:sprint` | Create, start or complete a sprint |
| `:link` | Choose the story of a pull request |
| `:log` | Everything you and your agents did |
| `:sync` | Get new data now |
| `:q` | Close cruisectl; the engine keeps running |
| `:shutdown` | Stop the engine |

### Kanban boards

A board without sprints shows all of its stories in their columns. If it has a backlog, `:backlog` lists the board and the backlog, and `b` takes a story from one to the other. In a company-managed project the backlog is a column of the board, so there the story gets another status. In a team-managed project, finished stories stay on the board.

A column with a limit shows `3/4`. With `! 5/4` it has too many stories, and with `! 1 (min 2)` too few. That is only a warning, and you can still move every story.

### New stories

`w` opens a form for a new story. The description starts with the template of its work type, and `Enter` on it opens your editor: the one in `$VISUAL` or `$EDITOR`, or else `nvim`, `vim` or `vi`. `Ctrl+s` creates the story.

What you type is kept as a draft on your computer until Jira has the story. Drafts stand in the backlog, or in the sprint you chose, marked as "not saved"; `Enter` opens them again. If Jira's answer gets lost, cruisectl looks for the story and never creates it a second time unless you say so. If a terminal closes while your editor is open, the next start offers what you saved there. If you change a draft in two windows, both texts stay.

### Editing a story

`e` opens the same form for a story that Jira has: under the cursor on the board and in the lists, or the one that is open. `Ctrl+s` saves only what you changed. What your project's edit screen in Jira doesn't have is locked, and the form says why.

Before it saves, cruisectl looks at what Jira has now. If somebody else changed another field or another paragraph, both changes stay. If it's the same one, you see both versions and decide. A description that can't come back from your editor as it was is locked; `Enter` on it opens your browser. If your text no longer has a picture or a file, cruisectl asks before it saves.

A change that isn't in Jira yet is kept on your computer. The story says "change not saved", and `e` goes on with it. `u` takes a saved change back, unless somebody changed the same field since.

### Comments and time

`c` writes a comment on the story that is open or selected, and `T` logs time on it. In the text of a story, `C` answers the comment under the cursor and `E` edits it if it's yours. Comments are written in Markdown, in the form or with `Ctrl+e` in your editor. `@` offers the people whom you can mention. `Ctrl+s` sends.

The form says who will see the comment. An answer to a comment that only some people can see stays among them.

What you type is kept as a draft until Jira has it, and `:unsent` lists what is left. If Jira's answer gets lost, cruisectl looks for the comment and never sends it a second time unless you say so. If your comment was changed in Jira while you were editing it, cruisectl shows both texts and asks.

If other people can see your comment than the form said, or cruisectl can't find out who can, it warns you. The warning stays in `:unsent` until you have read it.

### Sprints

`B` or `:sprint` lists what you can do with the sprints of your board. `:sprint create`, `:sprint start` and `:sprint close` go there directly. Before a sprint ends, cruisectl shows what is still open in it, also stories that your board hides, and asks where those of your board go. Stories of other boards go to their own backlogs. It ends the sprint only after everything open has left it, and only after you typed its name, because Jira can't take that back. If anything goes wrong on the way, the sprint stays open, and cruisectl names the stories that have already left it.

In the backlog, `M` lists the sprints and the backlog, to move the story or all selected ones there. If two sprints have the same name, their IDs in Jira stand beside them.

### Terminals

`:shell` opens a shell in the folder of one of your repos. It keeps running when you leave it or close cruisectl, and `:agents` lists it. `Enter` opens it again.

The line above the program says where your keys go:

- **TYPING**: to the program. `Ctrl+q` leads out, and so does `Ctrl+\` `Ctrl+n`. Press `Ctrl+q` twice within a second to send it. If the window is too small to show anything, `:q` closes cruisectl here as well.
- **NAVIGATION**: to cruisectl. `i` or `Enter` types again, and `Esc` goes back to the list.

| Key | In navigation |
|---|---|
| `i` | Type in the terminal |
| `v` | Select several items |
| `V` | Select lines |
| `y` | Copy |
| `gs` | Open its story |

Moving, `/` and `n` work there as well, also in older lines. `o` opens a link after showing you where it leads, and `R` helps if a crashed program left the terminal in a mess.

Drag to select, and use the wheel to see older lines. A program that wants the mouse gets it while you type. A program can use your clipboard only after you allow it.

If a program needs `Ctrl+q`, choose another key at the top of your settings file: Ctrl or Alt with a key, or a function key. Keys that a pasted text contains or that programs can't do without, such as `Ctrl+j` and `Ctrl+c`, are refused. If your terminal doesn't mark what you paste, only a control character that really is in the text can end typing. `Ctrl+\` `Ctrl+n` always works.

```toml
leave_terminal = "ctrl+g"
```

### Panes and tabs

`:agents` can show several sessions, shells and stories side by side, so you can follow them at once. The keys are those of Neovim and work in **NAVIGATION**; while you type, `Ctrl+w` goes to the program. Press `Ctrl+w` and look at the hints at the top: they say what can follow.

| Key | What it does with panes |
|---|---|
| `Ctrl+w h` | Left pane |
| `Ctrl+w j` | Pane below |
| `Ctrl+w k` | Pane above |
| `Ctrl+w l` | Right pane |
| `Ctrl+w v` | Split side by side |
| `Ctrl+w s` | Split above and below |
| `Ctrl+w q` | Close the pane |
| `Ctrl+w z` | Full screen and back |
| `Ctrl+w H` | Move the pane left |
| `Ctrl+w J` | Move the pane down |
| `Ctrl+w K` | Move the pane up |
| `Ctrl+w L` | Move the pane right |
| `Ctrl+w x` | Swap with next pane |
| `Ctrl+w >` | Wider pane |
| `Ctrl+w <` | Narrower pane |
| `Ctrl+w +` | Taller pane |
| `Ctrl+w -` | Shorter pane |
| `Ctrl+w =` | Equal panes |
| `Ctrl+w 1` | Panes in columns |
| `Ctrl+w 2` | Panes in rows |
| `Ctrl+w 3` | Panes in a grid |
| `Ctrl+w 4` | One large pane |
| `Ctrl+w t` | New tab for panes |
| `Ctrl+w T` | Pane to a new tab |
| `Ctrl+w n` | Next tab of panes |
| `Ctrl+w p` | Previous tab of panes |
| `Ctrl+w a` | Choose this pane |
| `Ctrl+w b` | Type in chosen panes |

A new pane shows the list of sessions. `Enter` opens one there, `gs` opens its story, and `Esc` leads back to the list. Closing a pane ends nothing: the session keeps running and stays in the list. A number before a size key is the number of columns or rows.

The title of a pane says what runs there and how it is. **NEEDS YOU** marks one that waits for you. In a window with fewer than 100 columns, panes that lie side by side are shown one at a time, and all of them come back when the window grows. If several panes show the same session, it gets the size of the one you used last. If two sessions have the same name, both get a number, such as **shell in api 2**, and keep it.

Your panes and tabs are there again after a restart of cruisectl. Nothing is started or typed because of that.

To type into several sessions at once, choose each with `Ctrl+w a` and turn it on with `Ctrl+w b`. As long as **TYPING IN 3 SESSIONS** is shown, all of them get your keys. It ends when one of them is out of view or has ended, when you go to another tab, and with cruisectl. A paste that could run something asks first and names all of them.

With the mouse, a first click chooses a pane. Drag a border to resize, a title to move its pane, or a session from the list to open it where you drop it. On the edge of a pane it gets a place of its own, and in the middle it takes the place of what is there, which keeps running. `Esc` cancels.

### Stories by an AI

`:ai pay by invoice` writes the whole story from your note, in your template and in the language of the note, and creates it in the backlog. The writing is done by an AI program that you have installed: Claude Code, GitHub Copilot CLI or OpenCode. It gets no tools and never talks to Jira. Your note is a draft in the backlog before anything else happens. Before the first text goes to a program, cruisectl asks you, and names the address if your settings of the program have another one. If you say no, the draft stays.

You can go on working meanwhile; the card says "AI is writing", and `Enter` on it lets you stop the AI at any time. Right after a story was created, `u` deletes it again if nobody has changed it. The story stays a draft and says why if:

- a required field is missing, or the answer doesn't fit the template
- a story with the same words in its title exists, you used the same note in the last 24 hours, or a draft or a story on its way came from it
- a list of the board couldn't be read in full, so cruisectl can't know whether the story exists

If another story is only close to the new one, the message names it. If you try the same note again, the new draft takes the place of the old one, unless you have changed that.

To look at every story before it is created, set `ai_stories = "draft"` for a repo. `:ai!` does the other one of the two once.

```toml
[ai]
programs = ["claude", "opencode: ollama/qwen3:8b"] # the first one is asked

[[repos]]
path = "~/work/web"
jira_projects = ["PAY"]
ai_stories = "draft"
```

Without a note, `:ai` looks for stories that are missing: in the epic of the story under the cursor, or in the whole backlog. It shows up to five suggestions and marks those that are like a story you have. `v` picks several, `a` answers a question of the AI, `x` never shows a suggestion again (`u` brings it back), `:ai` once more stops the search, and `Enter` writes and creates the picked ones. For this, the AI gets the titles of the stories on your board, the text of the epic and that of two stories.

If a repo names `agents`, no other program gets its stories. Without `agents`, or with an empty list, every program under `[ai]` may write stories, after you agreed. It never sees your code. `programs = []` turns this off.

### The mouse

Everything on the screen can be clicked, and nothing needs a mouse. A click selects and a double click opens. A right click lists what you can do with a story, or with all selected ones, and the wheel scrolls what is under the pointer. Drag a card to another column, or a story of the backlog to another place or onto the name of a sprint; `Esc` cancels. To select text, hold `Shift`; in some terminals it is another key. To turn the mouse off, put this at the top of your settings file:

```
mouse = false
```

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

The engine of the demo also ends on its own, 10 minutes after you close the UI, unless a shell still runs in it. The next demo then starts afresh. Without `--demo`, `cruisectl stop` stops the engine of your own data.

## Proxies

Requests to Jira and GitHub use the proxy in `HTTPS_PROXY` or `ALL_PROXY`. For a SOCKS proxy that should also look up names, write `socks5h://` instead of `socks5://`.

## What agents and tests can reach

cruisectl can't hand a story to an agent yet. This is how it will work, and the settings are read already.

An agent that works by itself, and the tests that it runs, get a network of their own. Your other programs, your local network and the rest of the internet are not in it. An agent reaches only the service of its AI, and tests reach only the servers that they start themselves. If something else was needed, cruisectl names it.

You can allow more for each repo:

```toml
[[repos]]
path = "~/work/web"
package_servers = ["registry.npmjs.org"] # for agents that change files, and for tests
local_port = 5432 # a port of this computer, for tests
```

**Every service that can be reached can still receive data**, a server on this list and also the service of the AI. Whatever an agent or a test can read, such as your code, it could send there, even to the account of somebody else. So name only servers that you trust.

An agent can't use the local port itself, but it writes the tests, and those can. So name no port behind which something important lies.

The connections go straight to the internet and don't use your own proxy.

## Files

| What | Where |
|---|---|
| Settings | `~/.config/cruisectl/<profile>.toml` |
| Data, logs and your panes | `~/.local/share/cruisectl/<profile>/` |
| Socket of the engine | `$XDG_RUNTIME_DIR/cruisectl/<profile>/` |

The profile is `default` unless you choose one with `--profile`; the demo uses `demo`. To remove everything, stop the engine and delete these folders.

## The idea

Working on a story means switching between Jira, GitHub, CI logs and a terminal full of coding agents. cruisectl is meant to bring them together:

- **Stories:** see your board and backlog, move stories and plan what comes next
- **Pull requests:** follow reviews and new comments, and reply to them
- **Pipelines:** watch GitHub Actions runs and jump to the lines that failed
- **Agents:** hand a story to a coding agent and follow its work, from the first commit to a clean draft PR

You stay in charge: agents work on their own branches, and merging is always up to you.

## Contributing

See [CONTRIBUTING.md](CONTRIBUTING.md).

## License

[Apache 2.0](LICENSE)

cruisectl is an independent project. It is not affiliated with or endorsed by Atlassian, GitHub or the makers of the coding agents. Jira, GitHub and other names are trademarks of their owners.
