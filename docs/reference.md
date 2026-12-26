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
| `:shell` | Open a shell |
| `:run` | Start a workflow of GitHub Actions |
| `:new` | Write a new story |
| `:log-time` | Log time on the story |
| `:unsent` | Comments and time that Jira doesn't have yet, and comments to check |
| `:ai` | Let an AI write a story from the words behind it, or suggest the next ones |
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

Nothing begins by itself: an agent works on a story only after you hand it over. These are the limits, with the values that count if you set none:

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
pr_template = "docs/pr.md" # only if the repo has several templates or keeps it in an unusual place
public_story = true # tell about the story even if everybody can see the repo; see below
review_column = "In Review" # where stories wait for the team
```

An agent first reads the code and writes a plan, then it builds the story. If it can't go on without you, it asks. It gets the story, the files `CLAUDE.md` and `AGENTS.md` from the main branch of the repo and what you have written to it. It gets no comments and no attachments. Before each of these steps, cruisectl reads the story again and looks whether your settings still allow the agent. If the story has changed, the agent hears that, and also that its plan is older. An agent gets no more time and money than what is left for the story.

After that, cruisectl runs your `test` command in a copy of the files. The copy has only what a commit would have, so files that Git ignores aren't there, such as installed packages or the output of a build. Let the command install what it needs, and allow the servers for that as the next section says. Submodules are empty. The copy has a Git folder of its own, in which all files are staged. What tests commit there is never pushed.

Tests don't see your home folder. A program that is installed there, such as `cargo` from rustup or `node` from nvm, can't run, and there is no setting for that yet. One for the whole system can.

If the tests fail, the agent gets their output and tries to repair the code. If the reason isn't in the code, such as a program that is missing or a server that isn't allowed, the agent is told to change nothing and to say what is missing, and cruisectl asks you. It also asks after the third failed run in a row. Once you have installed or allowed what is missing, go on: the tests run again before another agent gets to work. Nothing is committed before the tests pass, and then with a message of cruisectl. If the agent commits by itself, only its files count, not its commits. If it leaves something in a Git stash, cruisectl asks you once. Go on without it, or get it first: in the work folder of the story, run `git fetch <folder> refs/stash` and then `git stash apply FETCH_HEAD`, where `<folder>` is the newest one for this story in `git/old` of your data folder. Run no other Git command there: the agent could write the settings of that folder, and Git starts programs that they name. Without a `test` command, nobody tests the files, and the story goes on without it.

Then cruisectl pushes the branch and opens a pull request, always as a draft and without asking anybody for a review:

- It never pushes to the main branch, never with force and never over a commit of somebody else. It also stops if you are logged in to GitHub as somebody else than when the story began. Git has a login of its own, which cruisectl can't compare. Without the right `workflow`, Git can't push changes of workflows, and cruisectl shows the command that adds it.
- If you have opened one for the branch already, cruisectl takes that one and only adds its own part below your words. If it was closed, or is of somebody else, cruisectl asks. If the repo allows no drafts, cruisectl opens none and asks.
- The title is the one of the story in the form that you set or that the repo uses. The commits have the same. If GitHub can't be reached when something is committed, the commit tells nothing about the story, as in a public repo.
- If a check refuses this title, cruisectl changes it once, for example from "Pay by card" to "feat: pay by card", and no agent hears of it. It knows such a check by its name, such as "PR title", or by its first error if that quotes the whole title. If the check refuses the new title too, if you have set `pr_title`, or if somebody else has changed the title, cruisectl leaves it as it is and asks you.
- The template of the repo comes first. The agent writes something below its headings, but ticks no boxes. Below it is the part of cruisectl: who wrote the change, whether the tests passed, which weakened checks you have accepted and why, what the second agent has found and what became of it, with your reason if you left a finding, and what the first agent says about the change. Secrets that cruisectl knows, your home folder and the work folder are taken out.
- cruisectl only updates its own part, between two marks that you see when you edit the description. If somebody changes that part or deletes it, it stays as it is.

If everybody can see the repo, or GitHub doesn't say, the story stays private: its texts and its address are in no title, text, commit or name of a branch. The title is one of the agent then, in the form that you set but without the key. Only the key of the story is in the name of the branch and in the part of cruisectl. cruisectl takes the title, the criteria, the sentences of the description, the titles of subtasks and linked stories and the address out of what the first agent says, also if they are hidden in the signs of Markdown. It also looks for their parts, for example without a label such as `AC1:` in front, so a few usual words can be missing in the text. Only titles of subtasks and linked stories such as "Unit tests", with two short words, stay. If somebody could still read them there, or six words of the story in a row, it leaves the words of the agent out. It can't notice if the agent tells the story in other words. Of the second agent, only the places of its findings and what became of them are shown, without its words and without the reasons that anybody gave. If you want colleagues to read about the story, set `public_story` in all folders of the repo.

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
