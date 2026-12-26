# Guide

Press `?` in cruisectl for all keys. The [reference](reference.md) lists the most important ones, and all commands.

## The demo

The demo needs no login and no network. Type `:board`, move a card with `L`, and take it back with `u`. To see a refused change, go to `PAY-133` in the column In Review, with `l` twice and `j` once, and move it to Done with `L`. Quit with `:q`.

`:ai pay by invoice` shows how a story is written. The AI of the demo is made up.

## New stories

`w` opens a form for a new story. The description starts with the template of its work type, and `Enter` on it opens your editor: the one in `$VISUAL` or `$EDITOR`, or else `nvim`, `vim` or `vi`. `Ctrl+s` creates the story.

What you type is kept as a draft on your computer until Jira has the story. Drafts stand in the backlog, or in the sprint you chose, marked as "not saved"; `Enter` opens them again. If Jira's answer gets lost, cruisectl looks for the story and never creates it a second time unless you say so. If a terminal closes while your editor is open, the next start offers what you saved there. If you change a draft in two windows, both texts stay.

## Editing a story

`e` opens the same form for a story that Jira has: under the cursor on the board and in the lists, or the one that is open. `Ctrl+s` saves only what you changed. What your project's edit screen in Jira doesn't have is locked, and the form says why.

Before it saves, cruisectl looks at what Jira has now. If somebody else changed another field or another paragraph, both changes stay. If it's the same one, you see both versions and decide. A description that can't come back from your editor as it was is locked; `Enter` on it opens your browser. If your text no longer has a picture or a file, cruisectl asks before it saves.

A change that isn't in Jira yet is kept on your computer. The story says "change not saved", and `e` goes on with it. `u` takes a saved change back, unless somebody changed the same field since.

## Comments and time

`c` writes a comment on the story that is open or selected, and `T` logs time on it. In the text of a story, `C` answers the comment under the cursor and `E` edits it if it's yours. Comments are written in Markdown, in the form or with `Ctrl+e` in your editor. `@` offers the people whom you can mention. `Ctrl+s` sends.

The form says who will see the comment. An answer to a comment that only some people can see stays among them.

What you type is kept as a draft until Jira has it, and `:unsent` lists what is left. If Jira's answer gets lost, cruisectl looks for the comment and never sends it a second time unless you say so. If your comment was changed in Jira while you were editing it, cruisectl shows both texts and asks.

If other people can see your comment than the form said, or cruisectl can't find out who can, it warns you. The warning stays in `:unsent` until you have read it.

## Sprints

`B` or `:sprint` lists what you can do with the sprints of your board. `:sprint create`, `:sprint start` and `:sprint close` go there directly. Before a sprint ends, cruisectl shows what is still open in it, also stories that your board hides, and asks where those of your board go. Stories of other boards go to their own backlogs. It ends the sprint only after everything open has left it, and only after you typed its name, because Jira can't take that back. If anything goes wrong on the way, the sprint stays open, and cruisectl names the stories that have already left it.

In the backlog, `M` lists the sprints and the backlog, to move the story or all selected ones there. If two sprints have the same name, their IDs in Jira stand beside them wherever you choose a sprint, and in the backlog. To complete such a sprint, you type its name and its ID.

## Kanban boards

A board without sprints shows all of its stories in their columns. If it has a backlog, `:backlog` lists the board and the backlog, and `b` takes a story from one to the other. In a company-managed project the backlog is a column of the board, so there the story gets another status. In a team-managed project, finished stories stay on the board.

A column with a limit shows `3/4`. With `! 5/4` it has too many stories, and with `! 1 (min 2)` too few. That is only a warning, and you can still move every story.

## Pull requests and their stories

The board shows the open pull requests of a story, and `:work` those that wait for you. For each repo, cruisectl reads at most 100.

A pull request belongs to the story whose key is in its branch, or else in its title. A key that is only in its text is a guess, marked with `?`. If that is wrong, select the pull request in `:work` or open it, and type `:link`. It offers the stories of your board, "No story", and later also to let the branch and the title decide again. This changes nothing on GitHub.

## Comments on a pull request

The Review tab shows all comments of a pull request by conversation: first those where somebody waits, then the answered ones, then the resolved ones. A conversation about a line shows the code that it is about. If that code has changed since, it is marked as outdated and shows the lines as they were. A suggestion is shown as a change. Comments of an AI are marked with "(AI)", yours with "(you)".

`Enter` folds a conversation or shows all of it. For the comment under the cursor:

- `c` writes an answer. A general comment has no conversation on GitHub, so the answer goes below the pull request. While you have a review on GitHub that you began and didn't send, GitHub takes no answers in conversations.
- `a` resolves the conversation, or opens it again. It only resolves what you could read: if somebody has written there or changed a comment since, it changes nothing and tells you to look again. Opening a conversation again also takes back what you said here about its comments. If GitHub doesn't let you resolve it, or there is nothing to resolve, `a` marks a comment of a person or an overview by Copilot as seen, so that it no longer counts under "Needs you". Press `a` again to take that back.
- `x` rejects a comment of an AI. You have to say why.

That you have seen or rejected a comment stays on your computer, and on GitHub nothing changes. Every comment of an AI but such an overview has to be resolved or rejected before the pull request is `clean`; to have seen it isn't enough. If the AI changes the text of a comment later, what you said about the old text no longer counts. In a conversation that is resolved on GitHub, such a change isn't noticed.

If the AI writes something new in a conversation that you rejected, or that is resolved on GitHub, that waits for you again. Reject it, or press `a` twice to open the conversation and resolve it once more. GitHub doesn't say when a conversation was resolved, so cruisectl compares it with what it read before. It can't notice a comment that was already there when it first read the conversation as resolved. Of a conversation with more than 50 comments it reads only the first 50, so it can't notice newer ones once that is resolved. What a person writes in a resolved conversation doesn't open it again.

If you leave the form, it asks whether to keep your text. If GitHub's answer gets lost, cruisectl looks for your comment and doesn't send it a second time by itself.

## From a branch to a merge

`:pr` opens a pull request for a branch that is on GitHub. In a story, it finds the branch by its key if a workflow has run there. The text comes from the template of the repo, and the pull request is a draft unless you choose otherwise.

To review one, open its Changes tab. `c` writes a note on the line under the cursor, or on the lines you selected with `V`. Your notes stay on this computer until `a` or `x` sends them all in one review: `a` approves, `x` asks for changes, and you can also choose only to comment. On your own pull request, GitHub only lets you comment.

If new commits came in between, your notes move along with their lines, and the form says how many have moved and which line each was on before. A note only moves if the nearest lines with words or numbers around it show that it is the same place. If those have changed too, or other code reads the same, the note is listed without a line, and `Ctrl+t` puts it into the text. Check the lines before you send: cruisectl compares only the code, not what it means.

`p` sends a pull request to the team: it is no draft any more, and the people and teams you name are asked for a review. You can ask Copilot too. That can cost money, so it has a field and a question of its own.

`:merge` shows the commit, the branch it goes into, whether GitHub would merge it, and the ways the repo allows. You can change the title and the text that GitHub proposes. A merge queue decides about these itself. After the merge, cruisectl offers to delete the branch. It also offers to move the story to the last column, if this was the last open pull request of the story, the link between them isn't a guess and it went into the default branch. It does neither by itself, and it forgets the offer if you close it before.

Some things to know:

- Before anything goes out, a question names the pull request and the commit, and what isn't clean or not known about it. A yes means that you want it anyway.
- A review, a merge and `p` are for the commit you saw. If there is a newer one, nothing is sent. The same goes for a merge if the pull request goes into another branch by then. GitHub can't check that branch itself, so a change in the last seconds before a merge can go unnoticed.
- cruisectl never merges past the rules of a repo, and not a pull request that is part of a stack. Do that in the browser.
- One review of a pull request goes out at a time. If GitHub's answer to one got lost, the question before the next one says so first. Its notes stay until you or cruisectl have found out what became of it. A note that went out can only be changed on GitHub. If you still have it open here and write something else, that becomes a new note.
- "In the queue" isn't merged. The log says what became of it.
- Where a deployment waits, `a` and `x` are about the deployment. The code is approved in the Changes tab.

## What a pull request waits for

The card of a story and the overview say how its open pull requests stand:

- `clean`: every check has passed, nothing conflicts, and no comment of an AI is open.
- `not clean`: something has to be fixed.
- `not proven`: cruisectl can't tell, for example because a check still runs or a required one never started.

The card shows the most important reason, the overview all of them. Whether GitHub would merge is on a line of its own, because a pull request can be clean and still need an approval.

A review by Copilot only counts if it is about the newest commit and shows that Copilot has really looked at it. Of other AIs, only their comments and the changes they ask for count.

If a workflow run starts later on the same commit and never gets a job, for example because its file is broken, a pull request can still say `clean`. cruisectl only notices such a run once you open the pull request.

A review or an answer that takes more than two days is marked as too long. Weekends don't count.

## Stories by an AI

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

## Is a story ready?

`:ready` checks the story under the cursor, or the one that is open: is it clear, can its criteria be tested, and is it small enough for one pull request? A right click on the story has the same. What cruisectl can tell by itself, such as missing criteria, costs nothing. Otherwise it asks the first AI program that may write your stories. That program gets the text of the story, its criteria and comments, the names of its files, and the titles of its subtasks and linked stories. It gets no tools, and it doesn't see your code. cruisectl asks you before the first story goes there. `:ready` once more stops the check.

The backlog and the board then show whether the story is ready, unclear or too big. The Story tab tells who said so, why, and which questions are open. As long as nothing about the story changes, checking it again costs nothing.

If anything in Jira happened to the story after the check, also a comment or a move, the mark says "check again". Open the story: if everything that was checked is still the same, the mark counts again without a new check.

`:ready yes` says that the story is ready, whatever an AI thinks. `:ready no` takes that back.

`:ready ask` opens a comment with the open questions. Change them as you like. When you send it, cruisectl first shows the whole text, and nothing goes to Jira before you say yes.

cruisectl never checks a story by itself for these marks, and it checks one at a time.

## Terminals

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

If a program needs `Ctrl+q`, choose another key at the top of your [settings file](reference.md#files): Ctrl or Alt with a key, or a function key. Keys that a pasted text contains or that programs can't do without, such as `Ctrl+j` and `Ctrl+c`, are refused. If your terminal doesn't mark what you paste, only a control character that really is in the text can end typing. `Ctrl+\` `Ctrl+n` always works.

```toml
leave_terminal = "ctrl+g"
```

## An agent for a story

`s` on a story starts an AI program in a terminal, which gets the story and works on it with you. For now this is only Claude Code. It needs a repo whose settings allow it:

```toml
[[repos]]
path = "~/work/web"
jira_projects = ["PAY"] # these stories find this repo first
agents = ["claude"] # or "claude: opus" for a model
```

First you see the repo, the branch and everything that the agent is told. Change the instructions as you like, also in your editor with `Ctrl+e`. The text of the story comes from Jira and can't be changed there. `Ctrl+s` starts the agent. If the story, the branch or your settings changed meanwhile, nothing starts and you see the form again. `Esc` closes it and keeps your words until you close cruisectl.

If the story isn't where the work is on your board, it moves there once the agent has started. The form says so and lets you turn that off, and `u` undoes it. After you move a story there yourself, the message offers **Start an agent**. It never starts an agent by itself.

The agent works in a sandbox, in a folder and on a branch of its own. A new branch begins with the newest commit of the main branch; if there already is one for the story, the agent goes on with it. It asks you in its terminal before it changes files or runs commands. It doesn't ask for commands that only read, or for what the settings of Claude Code in the repo allow, so look at its `.claude/settings.json` if others can change it. What it can reach is [in the reference](reference.md#what-agents-and-tests-can-reach).

The first time, the agent needs a login of its own. cruisectl then shows you the command for that, and `Ctrl+y` copies it.

While it works:

- Read its files as much as you like, but don't commit or switch branches in its folder. If you do, cruisectl stops the agent, because its files would get mixed up.
- Only one agent works on a branch. A second one has to wait until the first one has ended.
- `:agents` lists it, also after you closed cruisectl.

After its end, its commits get onto the branch in that folder. Files that it didn't commit stay there too, and the next agent for the story goes on with them. If you both made commits, nothing is merged; the entry in `:agents` tells you the commands for it. They first commit all that lies in the folder, because the files of the agent are there already and Git would refuse to merge over them. So look with `git status` first, and move away what doesn't belong in the repo, such as a file with a password: the next push takes everything along, and what was committed once stays in the history even if a later commit deletes it. If Git then finds nothing to commit, go on with the merge. An entry with **note** has something to say: select it, or open it. cruisectl pushes nothing.

## Panes and tabs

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

## The mouse

Everything on the screen can be clicked, and nothing needs a mouse. A click selects and a double click opens. A right click lists what you can do with a story, or with all selected ones, and the wheel scrolls what is under the pointer. Drag a card to another column, or a story of the backlog to another place or onto the name of a sprint; `Esc` cancels. To select text, hold `Shift`; in some terminals it is another key. To turn the mouse off, put this at the top of your [settings file](reference.md#files):

```
mouse = false
```
