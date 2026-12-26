# Reference

## Keys

The most important keys. Press `?` in cruisectl for all of them.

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
| `s` | Start an agent |
| `a` | Approve or accept |
| `x` | Stop or reject |
| `p` | Send to the team |
| `r` | Run again |
| `u` | Undo |
| `:` | Type a command |
| `?` | All keys |

A number before a key repeats a move: `7j` goes down 7 times, and `7G` goes to line 7.

On the board, `/@lena` shows the cards of one person and `/@me` your own. More words after the name search in these cards.

In `:pipelines`, the same shows the runs of their pull requests. Words can name the repo, the workflow and the branch, such as `/api deploy main`.

On a run, `r` runs the failed jobs, all of them or a single one again, on the same commit as before, and `x` cancels it. `:run` starts a workflow and asks for what it needs.

On a run that waits for an approval, `a` approves and `x` rejects it. You see the run and its attempt, the commit, who started it and who may approve, and to approve you type the name of the environment. For environments in the setting `quick_environments`, a yes is enough.

In the Review tab, `c` answers the comment under the cursor, `a` resolves its conversation or opens it again, and `x` rejects a comment of an AI with a reason. The [guide](guide.md#comments-on-a-pull-request) says more.

On a pull request, `a` approves the code, `x` asks for changes and `p` sends it to the team. In its Changes tab, `c` writes a note on the selected lines. The guide has [the whole way](guide.md#from-a-branch-to-a-merge).

In a story, `Enter` also opens the link in the selected row, and `Esc` then goes back to the story before.

On a failed run in the Checks tab, `Enter` shows why it failed, with the lines of the log around the message. `Enter` again shows the whole log of the step, where `/` searches. Of a run that isn't over yet, you see the steps that are done.

| Command | What it does |
|---|---|
| `:work` | What needs you, and what is next |
| `:board` | The board of the sprint, or the whole board if it has no sprints |
| `:backlog` | The sprints and the backlog in order |
| `:pipelines` | Runs of GitHub Actions |
| `:agents` | Coding agents and shells |
| `:queue` | Stories that agents build by themselves |
| `:shell` | Open a shell |
| `:run` | Start a workflow of GitHub Actions |
| `:new` | Write a new story |
| `:log-time` | Log time on the story |
| `:unsent` | Comments and time that Jira doesn't have yet, and comments to check |
| `:ai` | Let an AI write a story from the words behind it, or suggest the next ones |
| `:ready` | Let an AI check whether the story is ready to start, or stop that. `:ready yes` and `:ready no` are your own word, and `:ready ask` puts the open questions into a comment |
| `:sprint` | Create, start or complete a sprint |
| `:link` | Choose the story of a pull request |
| `:pr` | Open a pull request |
| `:merge` | Merge a pull request |
| `:log` | Everything you and your agents did |
| `:sync` | Get new data now |
| `:q` | Close cruisectl; the engine keeps running |
| `:shutdown` | Stop the engine |

## Your own keys

Add the keys to your settings file, `~/.config/cruisectl/default.toml`:

```toml
[keys]
half_down = ["ctrl+d", "space"]
undo = ["U"]
next_tab = ["g t"]
```

A key that you set replaces the default keys of that action. For a sequence, put a space between the keys. [This list](../src/ui/actions.rs) has the names of all actions, such as `half_down`, with their default keys. The demo always uses the default keys.

## The engine

cruisectl starts a background process, the engine, which keeps running when you close the UI. To stop it, type `:shutdown` in the UI, or run:

```
cruisectl stop --demo
```

The engine of the demo also ends on its own, 10 minutes after you close the UI, unless a shell still runs in it. The next demo then starts afresh. Without `--demo`, `cruisectl stop` stops the engine of your own data.

## Agents that work by themselves

cruisectl can't hand a story to an agent that works by itself yet. You can already [work with one in a terminal](guide.md#an-agent-for-a-story). This section and the next one tell how it will work, and the settings are read already.

Nothing begins by itself: an agent works on a story only after you hand it over. The form of `s` will then let you choose whether it works in a terminal with you or by itself. It names the agent that reviews the change and shows how far it goes before it asks you. These are the limits, with the values that count if you set none:

```toml
[loop]
agents = 2 # how many work at the same time, for each profile
waiting_prs = 2 # no other story begins while so many pull requests that agents built wait for the team
minutes = 60 # for one step of an agent
turns = 200 # also for one step
hours = 4 # for all steps of a story together
dollars = 20 # for a story, as far as the agent tells its price
```

A repo can have more settings:

```toml
[[repos]]
path = "~/work/web"
agents = ["claude"] # who may see the code; with several folders of a repo, all have to allow it
ask_before_push = true # look at the commits before anything is pushed
test = "npm ci && npm test" # what has to pass before anything is committed
copilot_review = "lite" # or "balanced"; each review costs money, so it is off unless you set it
pr_title = "{type}: {title} ({key})" # without it, titles look like the ones that the repo has
review_column = "In Review" # where stories wait for the team
```

Before anything is planned, cruisectl checks whether the story is ready: clear enough, with criteria that can be tested, and small enough for one pull request. What it can tell by itself, such as missing criteria, costs nothing. Otherwise an agent reads the story with its comments, sees the names of its files and its linked stories, and looks at the code. It can't change anything. If the story isn't ready, or if nobody can tell, cruisectl asks you and shows the reason and the open questions. Answer the agent, change the story and check again, or go on anyway. Whoever plans the story then hears the questions together with your answer. The result is kept until something about the story changes, also a comment, a file or a linked story. Until then, handing the story over to the same repo again costs nothing. If an agent couldn't finish the check, you can also check again, which costs something each time. If the text of a story that was ready changes before it's planned, it's checked again. If you went on although the story wasn't ready, only a change of the story itself brings the question back. The check counts for the time and money of the story and gets a quarter of both at most. If that isn't enough, cruisectl asks you.

After that, an agent reads the code and writes a plan, then it builds the story. If it can't go on without you, it asks. It gets the story, the files `CLAUDE.md` and `AGENTS.md` from the main branch of the repo and what you have written to it. It gets no comments and no attachments. Before each of these steps, cruisectl reads the story again and looks whether your settings still allow the agent. If the story has changed, the agent hears that, and also that its plan is older. An agent gets no more time and money than what is left for the story.

After that, cruisectl runs your `test` command in a copy of the files. The copy has only what a commit would have, so files that Git ignores aren't there, such as installed packages or the output of a build. Let the command install what it needs, and allow the servers for that as the next section says. Submodules are empty. The copy has a Git folder of its own, in which all files are staged. What tests commit there is never pushed.

Tests and agents, also those in a terminal, don't see your home folder. A program that is installed there, such as `cargo` from rustup or `node` from nvm, can only run if you name its folders for the repo:

```toml
[[repos]]
path = "~/work/web"
tools = ["~/.cargo/bin", "~/.rustup"] # or "~/.nvm/versions/node/v22.12.0"
```

They can read these folders and run what is in there, but change nothing. If one is a `bin` folder or has one, its programs come before those of the system. A folder that is in your `PATH` already keeps its place there. If it has links to programs elsewhere, as `~/.local/bin` often does, name the folder to which they lead as well. Whatever is in such a folder can also reach the service of the AI, so name only folders with programs. cruisectl refuses those that are known to hold logins, such as `~/.cargo` or `~/.ssh`, but it doesn't know all of them. Programs of the whole system need no setting.

If the tests fail, the agent gets their output and tries to repair the code. If the reason isn't in the code, such as a program that is missing or a server that isn't allowed, the agent is told to change nothing and to say what is missing, and cruisectl asks you. It also asks after the third failed run in a row. Once you have installed or allowed what is missing, go on: the tests run again before another agent gets to work. Nothing is committed before the tests pass, and then with a message of cruisectl. If the agent commits by itself, only its files count, not its commits. If it leaves something in a Git stash, cruisectl asks you once. Go on without it, or get it first: in the work folder of the story, run `git fetch <folder> refs/stash` and then `git stash apply FETCH_HEAD`, where `<folder>` is the newest one for this story in `git/old` of your data folder. Run no other Git command there: the agent could write the settings of that folder, and Git starts programs that they name. Without a `test` command, nobody tests the files, and the story goes on without it.

`:queue` lists the stories that agents build by themselves: which one needs you, which ones are at work, and which ones wait to begin, in their order. `J` and `K` change that order. `Enter` opens a story on its Agent tab. There you see what the agent asks, the last run of the tests with what they couldn't reach, the steps with their time and price, the plan and where its work folder is. A bar stands before each line that an agent or another program wrote. A story that has ended says what it has left behind, such as changes that nobody has committed.

| Key | What it does there |
|---|---|
| `a` | Go on after a question, on the Agent tab. It shows the whole question first. After a pause it also works in `:queue`. If you have logged in to GitHub as somebody else since the story was handed over, it asks whether the work goes on as that login |
| `C` | Tell the agent what to do, on the Agent tab, when it asks something or has finished. `PgDn` and `PgUp` move a long question |
| `x` | Drop the work. It first shows what is only on this computer. The agent stops for good, and its branch and its work folder stay |

After the commit is pushed, a second agent reviews it. If your settings allow another program than the one that wrote the code, that one does it, otherwise the same one. You can also choose it yourself, for example with `reviewer = "claude"` in the repo. `"copilot"` there means the one on GitHub, which doesn't replace this review. The program that reviews needs a login for agents too. If you don't want to log in there, name the other one as the `reviewer`. The reviewer always starts a new conversation and hears neither the plan nor what the first agent says about its work. It only reads, in a copy of the pushed commit that is deleted afterwards. It gets the story, the changes, the title and the description of the pull request, the result of the tests, and what earlier reviews have found, with what was said about it. The changes of very large files are left out and named, so that it reads the files themselves. If its answer isn't complete, cruisectl asks for the review once more, and then you. If GitHub gives no answer before the review begins, cruisectl looks again every few minutes, lets other stories go on meanwhile, and asks you after about an hour.

The first agent has to fix the important findings, or say why one is wrong. Then the reviewer looks at that reason. If it doesn't agree, you decide: have it fixed, or leave it for a reason. That counts more than what any agent says about it. An agent can't settle a finding by itself.

Once a pull request is merged, or you drop a story, cruisectl forgets the agent's work on it after 30 days. The story in Jira, the branch, the pull request and the work folder stay as they are. The work stays on the list if something was only on your computer when it ended, such as files that nobody had committed, if you asked for something that no agent has done, or if cruisectl can't read all that it has saved about it. What you change in the folder by hand after the end doesn't count.

Claude Code and OpenCode can work by themselves. If you name a model, as in `"claude: opus"`, all folders of the repo have to allow the same one. For OpenCode:

- You need version 2, from 2.2.6 on.
- Name a model with its service, such as `agents = ["opencode: anthropic/claude-sonnet-5"]`. The service can be `anthropic`, `openai`, `opencode` or `openrouter`.
- Agents have a login of their own, and it has to be an API key. An account, such as the one of ChatGPT, doesn't work. If the key is missing, cruisectl shows the command to add it.
- OpenCode rarely says when a limit of the service ends. cruisectl then asks you how to go on.
- OpenCode sums up a long conversation by itself. What that costs is only known once the step has ended, so a step can cost more than `dollars` by that much.
- If OpenCode doesn't know the price of a model, `dollars` can't limit it. `minutes`, `turns` and `hours` still do.

Changes count within a minute. If the settings have a mistake or the file is gone, the last good ones stay, and after a start no work goes on before you have fixed it.

When the engine stops, the steps that run are ended, and the work goes on after the next start. Stories that wait to begin still do so then. cruisectl names all of them both times.

## What agents and tests can reach

An agent, and the tests that it runs, get a network of their own. Your other programs, your local network and the rest of the internet are not in it. An agent reaches only the service of its AI, and tests reach only the servers that they start themselves. If something else was needed, cruisectl names it.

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
