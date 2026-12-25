# Setup

[Install](../README.md#install) cruisectl first.

## Connect Jira

You need a site in Jira Cloud, whose address ends with `.atlassian.net`, and an [API token](https://id.atlassian.com/manage-profile/security/api-tokens). Then run:

```
cruisectl setup
```

It asks for your site, your email, the token and your project, tests them, and finds your board. The token goes into the keyring of your system, never into a file. The rest goes into your settings, `~/.config/cruisectl/default.toml`:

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
quick_environments = ["staging"] # approve deployments to these with a yes
```

To approve a deployment, you type the name of its environment. For those in `quick_environments`, a yes is enough. Write each name exactly as GitHub shows it: any other one still has to be typed. A change of this list counts at once. If two folders have the same repo, add the environment to both, and give both `github`: without it, a folder that is missing doesn't count.

Without `login`, the login of gh comes first, and your token counts only if gh isn't installed or nobody is logged in there. For GitHub Enterprise Cloud with an address of its own, add `host = "example.ghe.com"`. A saved token belongs to the host it was saved for, and cruisectl sends it only to the API of that host.

Without `read:org`, cruisectl can't name a team that has to review. If you add a scope to a token later, type `:sync` once. A fine-grained token works too, but GitHub doesn't let it read checks, so cruisectl can't tell whether a pull request is clean. For the pipeline runs it needs the permission "Actions: read", and to start, rerun or cancel them "Actions: write". To approve or reject deployments, it needs "Deployments: write".

`cruisectl logout github` removes the token, and the saved pull requests with it. A login of gh ends only with `gh auth logout`.

## Proxies

Requests to Jira and GitHub use the proxy in `HTTPS_PROXY` or `ALL_PROXY`. For a SOCKS proxy that should also look up names, write `socks5h://` instead of `socks5://`.
