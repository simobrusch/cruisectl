//! The rhythm and the parts of a fetch, against a GitHub with several repos.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};
use std::time::Duration;

use jiff::Timestamp;
use serde_json::{Value, json};

mod details;
mod pipelines;

use super::*;
use crate::domain::{ItemRef, PrId, PrState, RepoRight};
use crate::engine::hub::Hub;
use crate::github::GitHubCloud;
use crate::github::fake::{API, Data, Fake, Reply, Seen};
use crate::github::runs::tests::running;
use crate::github::tests::start;
use crate::ports::{GitHub, GitHubItem, GitHubPart, PortError};

const SHOP: [&str; 5] = ["shop/pay", "shop/web", "shop/api", "shop/ops", "shop/docs"];

/// A pull request as GitHub gives it, with nothing special about it.
pub(crate) fn node(number: u32) -> Value {
    json!({
        "number": number,
        "url": format!("https://github.com/shop/pay/pull/{number}"),
        "title": "Retry failed webhooks",
        "body": "",
        "isDraft": false,
        "state": "OPEN",
        "updatedAt": "2026-12-23T10:00:00Z",
        "mergedAt": null,
        "closedAt": null,
        "headRefName": format!("feat/{number}"),
        "headRefOid": "a1",
        "baseRefName": "main",
        "isCrossRepository": false,
        "headRepositoryOwner": {"login": "shop"},
        "author": {"__typename": "User", "login": "lena", "databaseId": 102},
        "mergeable": "MERGEABLE",
        "mergeStateStatus": "CLEAN",
        "reviewDecision": null,
        "isInMergeQueue": false,
        "isMergeQueueEnabled": false,
        "reviewRequests": {"totalCount": 0, "nodes": []},
        "latestOpinionatedReviews": {"totalCount": 0, "nodes": []},
        "reviewThreads": {"totalCount": 0, "nodes": []},
        "commits": {"nodes": [{"commit": {"oid": "a1", "statusCheckRollup": null}}]},
    })
}

fn merged(number: u32) -> Value {
    let mut pr = node(number);
    pr["state"] = json!("MERGED");
    pr["mergedAt"] = json!(Timestamp::now().to_string());
    pr
}

/// The pull requests of each repo, and what GitHub says instead of the list.
#[derive(Default)]
struct Shop {
    prs: HashMap<String, Vec<Value>>,
    broken: HashMap<String, Reply>,
    /// What GitHub says about any single one.
    one: Option<Reply>,
    /// The same when it's read in full.
    whole: Option<Reply>,
    /// Somebody pushes once the first page of one was read in full.
    pushes_after_a_page: bool,
    /// How long each page of one in full takes.
    takes: Duration,
    /// What an old protection asks for, by branch.
    protected: HashMap<String, Value>,
    /// GitHub gives `null` for this one in the list.
    left_out: Option<u32>,
    /// Each page after this one fails.
    last_page: Option<usize>,
}

impl Shop {
    fn repo(variables: &Value) -> String {
        let name = |key: &str| variables[key].as_str().expect("a name").to_string();
        format!("{}/{}", name("owner"), name("name"))
    }

    fn list(&self, variables: &Value) -> Reply {
        let repo = Self::repo(variables);
        if let Some(reply) = self.broken.get(&repo) {
            return reply.clone();
        }
        let open = self.prs.get(&repo).into_iter().flatten();
        let open: Vec<_> = open.filter(|pr| pr["state"] == "OPEN").collect();
        let start = variables["after"]
            .as_str()
            .map_or(0, |at| at.parse().expect("a number"));
        let first = usize::try_from(variables["first"].as_u64().expect("a number")).expect("small");
        let end = open.len().min(start + first);
        if self.last_page.is_some_and(|last| start >= last * first) {
            return Reply::says(500, "Oops");
        }
        let is_left_out =
            |pr: &&&Value| Some(&pr["number"]) == self.left_out.map(Value::from).as_ref();
        let nodes: Vec<_> = open[start..end]
            .iter()
            .map(|pr| Some(pr).filter(|pr| !is_left_out(pr)))
            .collect();
        let errors = if nodes.iter().all(Option::is_some) {
            &[][..]
        } else {
            &[("FORBIDDEN", NODE_4)]
        };
        Reply::graph(
            &json!({"repository": {
                "viewerPermission": "WRITE",
                "defaultBranchRef": {"name": "main"},
                "pullRequests": {
                    "pageInfo": {"hasNextPage": end < open.len(), "endCursor": end.to_string()},
                    "nodes": nodes,
                },
            }}),
            errors,
        )
    }

    fn one(&self, variables: &Value) -> Reply {
        if let Some(reply) = &self.one {
            return reply.clone();
        }
        let mut prs = self.prs.get(&Self::repo(variables)).into_iter().flatten();
        let pr = prs.find(|pr| pr["number"] == variables["number"]);
        let error = [("NOT_FOUND", "repository.pullRequest")];
        Reply::graph(
            &json!({"repository": {
                "viewerPermission": "WRITE",
                "defaultBranchRef": {"name": "main"},
                "pullRequest": pr,
            }}),
            if pr.is_some() { &[] } else { &error },
        )
    }

    /// One pull request in full.
    fn whole(&self, variables: &Value) -> Reply {
        if let Some(reply) = &self.whole {
            return reply.clone();
        }
        match self.in_full(variables) {
            Some(data) => Reply::graph(&data, &[]).after(self.takes),
            None => self.one(variables),
        }
    }

    /// What was said about one, which the same field has.
    fn talk(&self, variables: &Value) -> Reply {
        let mut asked = variables.clone();
        asked["isFirst"] = json!(true);
        self.whole(&asked)
    }

    /// A page of each list that is asked for. The field `whole` of a pull request
    /// has what only this question reads.
    fn in_full(&self, variables: &Value) -> Option<Value> {
        let mut prs = self.prs.get(&Self::repo(variables)).into_iter().flatten();
        let pr = prs.find(|pr| pr["number"] == variables["number"])?;
        let commit = &pr["commits"]["nodes"][0]["commit"];
        let rollup = &commit["statusCheckRollup"];
        let all = &pr["whole"]["checks"];
        let checks = if all.is_array() {
            all
        } else {
            &rollup["contexts"]
        };
        let contexts = page(checks, variables, "checks");
        let mut answer = if variables["isFirst"] == true {
            pr.clone()
        } else {
            json!({})
        };
        let whole = answer.as_object_mut().expect("an object");
        whole.remove("commits");
        whole.remove("whole");
        let is_pushed = self.pushes_after_a_page && variables["isFirst"] != true;
        let head = if is_pushed {
            &json!("b2")
        } else {
            &pr["headRefOid"]
        };
        whole.insert("at".into(), head.clone());
        whole.insert(
            "newest".into(),
            json!({"nodes": [{"commit": {
                "oid": commit["oid"],
                "statusCheckRollup": contexts.map(|contexts| json!({
                    "state": rollup["state"],
                    "contexts": contexts,
                })),
                "checkSuites": page(&pr["whole"]["suites"], variables, "suites"),
            }}]}),
        );
        for name in ["threads", "comments", "reviews", "files"] {
            whole.insert(
                name.into(),
                json!(page(&pr["whole"][name], variables, name)),
            );
        }
        let others = pr["whole"]["othersOnBranch"].as_u64().unwrap_or_default();
        whole.insert(
            "headRef".into(),
            json!({"associatedPullRequests": {"totalCount": 1 + others}}),
        );
        let asked = pr["whole"]["asked"].as_array().cloned();
        whole.insert("asked".into(), json!({"nodes": asked.unwrap_or_default()}));
        if variables["signatures"] == true {
            let signed = pr["whole"]["signatures"].clone();
            whole.insert("signatures".into(), signed);
        }
        Some(json!({"repository": {
            "viewerPermission": "WRITE",
            "defaultBranchRef": {"name": "main"},
            "pullRequest": answer,
        }}))
    }

    /// The data of the answer about this one of `shop/pay` in full.
    fn answer_in_full(&self, number: u32) -> Value {
        let mut asked = json!({
            "owner": "shop", "name": "pay", "number": number, "first": 100, "isFirst": true,
        });
        for name in [
            "threads", "comments", "reviews", "files", "checks", "suites",
        ] {
            asked[format!("with_{name}")] = json!(true);
        }
        self.in_full(&asked).expect("a pull request")
    }

    fn protection(&self, variables: &Value) -> Reply {
        let branch = variables["branch"].as_str().expect("a branch");
        let branch = branch.strip_prefix("refs/heads/").expect("a full name");
        let rule = self.protected.get(branch);
        Reply::graph(
            &json!({"repository": {"ref": {"refUpdateRule": rule}}}),
            &[],
        )
    }
}

/// The page of a list that the variables ask for, or `None` if they don't. The list
/// is `null`, its nodes, or an object with a count of its own.
fn page(list: &Value, variables: &Value, name: &str) -> Option<Value> {
    if variables[format!("with_{name}")] != true {
        return None;
    }
    let nodes = list.as_array().or_else(|| list["nodes"].as_array());
    if nodes.is_none() && name == "checks" {
        return None;
    }
    let nodes = nodes.cloned().unwrap_or_default();
    let start = variables[name]
        .as_str()
        .map_or(0, |at| at.parse().expect("a number"));
    let first = usize::try_from(variables["first"].as_u64().expect("a number")).expect("small");
    let end = nodes.len().min(start + first);
    Some(json!({
        "totalCount": list["totalCount"].as_u64().unwrap_or(nodes.len() as u64),
        "pageInfo": {"hasNextPage": end < nodes.len(), "endCursor": end.to_string()},
        "nodes": nodes[start..end],
    }))
}

pub(in crate::github) struct World {
    pub fake: Fake,
    shop: Arc<Mutex<Shop>>,
    pub cloud: GitHubCloud,
}

impl World {
    /// Every repo has these pull requests.
    pub async fn new(repos: &[&str], numbers: &[u32]) -> Self {
        Self::with(repos, numbers, false).await
    }

    async fn with(repos: &[&str], numbers: &[u32], notifications: bool) -> Self {
        let data = Data::default();
        let watched = Watched {
            teams: true,
            notifications,
            ..Watched::default()
        };
        Self::of(data, repos, numbers, watched).await
    }

    /// With a token that has only the scope `repo`.
    pub async fn without_teams(repos: &[&str], numbers: &[u32]) -> Self {
        let data = Data::default().scopes("repo");
        Self::of(data, repos, numbers, Watched::default()).await
    }

    async fn of(mut data: Data, repos: &[&str], numbers: &[u32], watched: Watched) -> Self {
        let mut shop = Shop::default();
        for repo in repos {
            let prs = numbers.iter().copied().map(node).collect();
            shop.prs.insert((*repo).into(), prs);
            data.actions.open(&format!("/repos/{repo}"));
            data.put(&format!("/repos/{repo}/rules/branches/main"), json!([]));
        }
        let shop = Arc::new(Mutex::new(shop));
        let (lists, ones) = (shop.clone(), shop.clone());
        let (wholes, protections) = (shop.clone(), shop.clone());
        let talks = shop.clone();
        let data = data
            .person("ghp_made-up-by-alex", 101, "alex")
            .page("/notifications", json!([]))
            .answers("OpenPrs", move |asked| {
                lists.lock().expect("lock").list(asked)
            })
            .answers("OnePr", move |asked| ones.lock().expect("lock").one(asked))
            .answers("WholePr", move |asked| {
                wholes.lock().expect("lock").whole(asked)
            })
            .answers("Talk", move |asked| talks.lock().expect("lock").talk(asked))
            .answers("Protection", move |asked| {
                protections.lock().expect("lock").protection(asked)
            });
        let (fake, client) = start(data).await;
        let watched = Watched {
            repos: repos.iter().map(ToString::to_string).collect(),
            ..watched
        };
        let cloud = GitHubCloud::new(client, watched);
        Self { fake, shop, cloud }
    }

    /// GitHub gives its lists, but no pull request in full.
    pub fn gives_only_lists(&self) {
        self.edit(|shop| shop.whole = Some(Reply::says(500, "Oops")));
    }

    /// What GitHub says about any single one in full.
    pub fn answers_in_full(&self, reply: Reply) {
        self.edit(|shop| shop.whole = Some(reply));
    }

    /// What GitHub says about this one of `shop/pay` in full.
    pub fn answer_in_full(&self, number: u32) -> Value {
        self.edit(|shop| shop.answer_in_full(number))
    }

    pub fn takes_for_a_page(&self, takes: Duration) {
        self.edit(|shop| shop.takes = takes);
    }

    /// Somebody pushes while one is read in full.
    pub fn pushes_after_a_page(&self) {
        self.edit(|shop| shop.pushes_after_a_page = true);
    }

    /// What the rules of `shop/pay` ask for before a merge into `main`.
    pub fn rules(&self, rules: Value) {
        let path = "/repos/shop/pay/rules/branches/main";
        self.fake.edit(|github| github.put(path, rules));
    }

    /// What the older protection of its `main` asks for.
    pub fn protect(&self, rule: Value) {
        self.edit(|shop| shop.protected.insert("main".into(), rule));
    }

    fn edit<T>(&self, change: impl FnOnce(&mut Shop) -> T) -> T {
        change(&mut self.shop.lock().expect("lock"))
    }

    pub fn put(&self, repo: &str, pr: Value) {
        self.edit(|shop| {
            let prs = shop.prs.get_mut(repo).expect("a repo");
            prs.retain(|known| known["number"] != pr["number"]);
            prs.insert(0, pr);
        });
    }

    pub fn run(&self, repo: &str, run: Value) {
        let repo = format!("/repos/{repo}");
        self.fake.edit(|github| github.actions.put(&repo, run));
    }

    pub fn breaks(&self, repo: &str, reply: Reply) {
        self.edit(|shop| shop.broken.insert(repo.into(), reply));
    }

    pub async fn fetch(&self, ask: &GitHubAsk) -> GitHubFetched {
        self.cloud.fetch(ask).await.expect("an answer")
    }

    /// What GitHub gives for every page of the list.
    fn gives(&self, repo: &str, nodes: &[Value], next: Option<&str>) {
        let data = json!({"repository": {
            "viewerPermission": "WRITE",
            "defaultBranchRef": {"name": "main"},
            "pullRequests": {
                "pageInfo": {"hasNextPage": next.is_some(), "endCursor": next},
                "nodes": nodes,
            },
        }});
        self.breaks(repo, Reply::graph(&data, &[]));
    }

    /// The questions with this name, by repo.
    pub fn asked(&self, name: &str) -> Vec<String> {
        let seen = self.fake.seen().into_iter();
        let seen = seen.filter(|seen| seen.url.path() == "/graphql");
        let seen = seen.filter(|seen| seen.operation().as_deref() == Some(name));
        seen.map(|seen| Shop::repo(&seen.json()["variables"]))
            .collect()
    }
}

pub(in crate::github) fn whole() -> GitHubAsk {
    GitHubAsk {
        watched: true,
        whole: true,
        ..GitHubAsk::default()
    }
}

/// The question of a round after the first one.
fn next() -> GitHubAsk {
    GitHubAsk {
        whole: false,
        ..whole()
    }
}

fn id(repo: &str, number: u32) -> PrId {
    let repo = repo.into();
    PrId { repo, number }
}

fn ids(fetched: &GitHubFetched) -> Vec<String> {
    let data = fetched.data.iter();
    let prs = data.flat_map(|data| &data.prs);
    prs.map(|pr| pr.id.to_string()).collect()
}

fn prs_of(repo: &str) -> GitHubPart {
    GitHubPart::Prs(repo.into())
}

async fn after(seconds: u64) {
    tokio::time::sleep(Duration::from_secs(seconds)).await;
}

#[tokio::test(start_paused = true)]
async fn five_repos_one_fails_four_stay_fresh() {
    let world = World::new(&SHOP, &[7]).await;
    world.breaks(
        "shop/api",
        Reply::graph(&json!({"repository": null}), &[("NOT_FOUND", "repository")]),
    );

    let fetched = world.fetch(&whole()).await;

    let expected = ["shop/pay#7", "shop/web#7", "shop/ops#7", "shop/docs#7"];
    assert_eq!(ids(&fetched), expected);
    let problem = "shop/api: Not found, or your login may not see it.";
    assert_eq!(fetched.problems, [problem]);
    let missing = |repo: &&str| fetched.missing.contains(&prs_of(repo));
    assert_eq!(SHOP.iter().filter(|repo| missing(repo)).count(), 1);
    assert!(missing(&"shop/api"));
    let data = fetched.data.expect("data");
    let repos: Vec<_> = data.repos.iter().map(|repo| repo.id.as_str()).collect();
    assert_eq!(repos, SHOP, "all of them are watched");
    assert_eq!(data.repos[0].right, RepoRight::Write);
    assert_eq!(data.repos[0].default_branch.as_deref(), Some("main"));
    assert_eq!(data.repos[2].right, RepoRight::Unknown);

    // The engine forgets the problems of each round, and it's still there.
    after(20).await;
    assert_eq!(world.fetch(&next()).await.problems, [problem]);
}

#[tokio::test(start_paused = true)]
async fn a_list_is_read_once_a_minute() {
    let world = World::new(&SHOP[..2], &[7]).await;
    world.fetch(&whole()).await;
    for _ in 0..2 {
        after(20).await;
        let quiet = world.fetch(&next()).await;
        assert_eq!(quiet.data, None, "nothing was read");
    }
    assert_eq!(world.asked("OpenPrs").len(), 2);

    after(20).await;
    let fetched = world.fetch(&next()).await;

    assert_eq!(world.asked("OpenPrs").len(), 4);
    assert_eq!(ids(&fetched), ["shop/pay#7", "shop/web#7"]);
}

#[tokio::test(start_paused = true)]
async fn whoever_syncs_by_hand_does_not_wait() {
    let world = World::new(&SHOP[..2], &[7]).await;
    world.fetch(&whole()).await;

    world.cloud.try_login_again();
    world.fetch(&next()).await;

    assert_eq!(world.asked("OpenPrs").len(), 4);
}

/// Many pull requests take GitHub longer, and it counts that time too.
#[tokio::test(start_paused = true)]
async fn long_lists_are_read_less_often() {
    let numbers: Vec<u32> = (1..=95).collect();
    let world = World::new(&SHOP[..3], &numbers).await;
    world.fetch(&whole()).await;
    assert_eq!(world.asked("OpenPrs").len(), 30);

    after(100).await;
    world.fetch(&next()).await;
    assert_eq!(world.asked("OpenPrs").len(), 30);

    after(25).await;
    world.fetch(&next()).await;
    assert_eq!(world.asked("OpenPrs").len(), 60);
}

#[tokio::test(start_paused = true)]
async fn more_than_100_are_named_as_a_gap() {
    let numbers: Vec<u32> = (1..=120).collect();
    let world = World::new(&SHOP[..1], &numbers).await;

    let fetched = world.fetch(&whole()).await;

    assert_eq!(ids(&fetched).len(), 100);
    assert_eq!(fetched.cut, [prs_of("shop/pay")]);
    let problem = "shop/pay has more than 100 open pull requests. \
                   Only the 100 that changed last are shown.";
    assert_eq!(fetched.problems, [problem]);
    assert_eq!(world.asked("OpenPrs").len(), 10);
}

/// Otherwise the first pull request would show only once all repos are read.
#[tokio::test(start_paused = true)]
async fn slow_repos_do_not_hold_up_the_others() {
    let world = World::new(&SHOP, &[7]).await;
    for repo in SHOP {
        let list = world
            .edit(|shop| shop.list(&json!({"owner": "shop", "name": &repo[5..], "first": 10})));
        world.breaks(repo, list.after(Duration::from_secs(9)));
    }

    let first = world.fetch(&whole()).await;
    assert_eq!(ids(&first), ["shop/pay#7", "shop/web#7"]);
    assert!(first.missing.contains(&prs_of("shop/api")));

    after(20).await;
    let second = world.fetch(&next()).await;
    assert_eq!(ids(&second), ["shop/api#7", "shop/ops#7"]);

    after(20).await;
    let third = world.fetch(&next()).await;
    assert_eq!(ids(&third), ["shop/docs#7", "shop/pay#7"]);
}

#[tokio::test(start_paused = true)]
async fn the_one_on_the_screen_is_read_every_time() {
    let world = World::new(&SHOP[..1], &[7, 8]).await;
    world.fetch(&whole()).await;
    let ask = GitHubAsk {
        on_screen: Some(ItemRef::Pr(id("shop/pay", 8))),
        ..next()
    };

    for _ in 0..2 {
        after(20).await;
        let fetched = world.fetch(&ask).await;
        assert_eq!(ids(&fetched), ["shop/pay#8"]);
        assert!(
            fetched.missing.contains(&prs_of("shop/pay")),
            "the other one stays"
        );
    }
    assert_eq!(world.asked("OnePr").len(), 2);
}

#[tokio::test(start_paused = true)]
async fn one_that_was_asked_for_and_is_not_there_is_gone() {
    let world = World::new(&SHOP[..1], &[7]).await;
    world.fetch(&whole()).await;
    let ask = GitHubAsk {
        changed: vec![id("shop/pay", 7), id("shop/pay", 9)],
        ..next()
    };

    let fetched = world.fetch(&ask).await;

    assert_eq!(ids(&fetched), ["shop/pay#7"]);
    assert_eq!(fetched.gone, [GitHubItem::Pr(id("shop/pay", 9))]);
    assert_eq!(fetched.problems, [""; 0]);
}

/// A repo that nobody may see says nothing about its pull requests.
#[tokio::test(start_paused = true)]
async fn one_whose_repo_can_not_be_read_is_not_gone() {
    let world = World::new(&SHOP[..1], &[7]).await;
    world.fetch(&whole()).await;
    let hidden = Reply::graph(&json!({"repository": null}), &[("NOT_FOUND", "repository")]);
    world.fake.edit(|data| {
        let old = std::mem::take(data);
        *data = old.answers("OnePr", move |_| hidden.clone());
    });
    let ask = GitHubAsk {
        changed: vec![id("shop/pay", 7)],
        ..next()
    };

    let fetched = world.fetch(&ask).await;

    assert_eq!((ids(&fetched), fetched.gone), (vec![], vec![]));
    let problem = "shop/pay#7: Not found, or your login may not see it.";
    assert_eq!(fetched.problems, [problem]);
}

/// The list has only the open ones, so the engine asks for the others by name.
#[tokio::test(start_paused = true)]
async fn a_merged_pr_is_read_once_more() {
    let world = World::new(&SHOP[..1], &[7, 8]).await;
    let mut hub = Hub::default();
    let round = async |hub: &mut Hub| {
        let ask = hub.next_ask(Timestamp::now());
        let fetched = world.fetch(&ask).await;
        hub.take(&ask, fetched, Timestamp::now()).expect("data");
    };
    round(&mut hub).await;
    world.put("shop/pay", merged(7));

    for _ in 0..8 {
        after(20).await;
        round(&mut hub).await;
    }

    let known = hub.data.prs.iter().find(|pr| pr.id.number == 7);
    let state = known.map(|pr| pr.state);
    assert!(matches!(state, Some(PrState::Merged(_))), "{state:?}");
    assert_eq!(world.asked("OnePr").len(), 1);
    assert_eq!(hub.data.prs.len(), 2);
}

/// Five busy repos with a pull request on the screen, all of it always new.
#[tokio::test(start_paused = true)]
async fn the_busiest_hour_stays_below_half() {
    let numbers: Vec<u32> = (1..=20).collect();
    let world = World::with(&SHOP, &numbers, true).await;
    for (repo, first) in SHOP.iter().zip([10, 20, 30, 40, 50]) {
        for id in first..first + 3 {
            world.run(repo, running(id));
        }
    }
    let ask = GitHubAsk {
        on_screen: Some(ItemRef::Pr(id("shop/pay", 8))),
        ..next()
    };
    world.fetch(&whole()).await;
    for round in 0..180 {
        after(20).await;
        let news = SHOP.map(|repo| news(repo, round));
        world
            .fake
            .edit(|data| data.put("/notifications", json!(news)));
        world.fetch(&ask).await;
    }

    let seen = world.fake.seen();
    let graphql = seen
        .iter()
        .filter(|seen| seen.url.path() == "/graphql")
        .count();
    let rest = seen.len() - graphql;
    assert!(graphql > 700, "it reads them all: {graphql}");
    assert!(graphql < 2_500, "{graphql} of 5,000");
    // Most of them are free, since nothing has changed. This counts them all.
    assert!(rest > 1_000, "it reads the jobs too: {rest}");
    assert!(rest < 2_500, "{rest} of 5,000");
}

fn news(repo: &str, minute: u32) -> Value {
    json!({
        "updated_at": format!("2026-12-24T{:02}:{:02}:00Z", minute / 60, minute % 60),
        "repository": {"full_name": repo},
        "subject": {"type": "PullRequest"},
    })
}

/// They depend on what the user watches there, so they only make a list come
/// sooner, and only if there is something new.
#[tokio::test(start_paused = true)]
async fn a_notification_makes_its_repo_come_sooner() {
    let world = World::with(&SHOP[..2], &[7], true).await;
    let old = json!([news("shop/pay", 1)]);
    world.fake.edit(|data| data.put("/notifications", old));
    world.fetch(&whole()).await;
    after(65).await;
    world.fetch(&next()).await;
    assert_eq!(world.asked("OpenPrs").len(), 4);

    let new = json!([news("Shop/Web", 5), news("shop/pay", 1)]);
    world.fake.edit(|data| data.put("/notifications", new));
    after(20).await;
    world.fetch(&next()).await;
    assert_eq!(
        world.asked("OpenPrs").len(),
        4,
        "GitHub wants a minute in between"
    );

    // The next minute starts with this question.
    after(40).await;
    world.fetch(&next()).await;
    let asked = world.asked("OpenPrs");
    assert_eq!(asked.len(), 6);
}

#[tokio::test(start_paused = true)]
async fn a_login_without_notifications_is_not_asked_for_them() {
    let world = World::new(&SHOP[..1], &[7]).await;

    world.fetch(&whole()).await;

    let seen = world.fake.seen();
    assert!(seen.iter().all(|seen| seen.url.path() != "/notifications"));
}

#[tokio::test(start_paused = true)]
async fn little_that_is_left_makes_the_pauses_longer() {
    let world = World::new(&SHOP[..1], &[7]).await;
    let list = world.edit(|shop| shop.list(&json!({"owner": "shop", "name": "pay", "first": 10})));
    world.breaks("shop/pay", list.clone().left("graphql", 1_000, 3_000));
    world.fetch(&whole()).await;

    after(65).await;
    // The runs have a limit of their own.
    assert_eq!(world.fetch(&next()).await.missing, [prs_of("shop/pay")]);
    after(65).await;
    world.fetch(&next()).await;
    assert_eq!(world.asked("OpenPrs").len(), 2);

    world.breaks("shop/pay", list.left("graphql", 100, 2_800));
    after(130).await;
    world.fetch(&next()).await;
    assert_eq!(world.asked("OpenPrs").len(), 3);
    after(300).await;
    let ask = GitHubAsk {
        on_screen: Some(ItemRef::Pr(id("shop/pay", 7))),
        ..next()
    };
    let fetched = world.fetch(&ask).await;
    assert_eq!(
        world.asked("OpenPrs").len(),
        3,
        "only what the user looks at"
    );
    assert_eq!(ids(&fetched), ["shop/pay#7"]);
    let problem = "Most of what GitHub allows per hour is used up. \
                   The pull requests are read again later.";
    assert_eq!(fetched.problems, [problem]);
}

/// It's about the login, so no repo can be better than the others.
#[tokio::test(start_paused = true)]
async fn a_refused_login_is_no_problem_of_a_repo() {
    let world = World::new(&SHOP, &[7]).await;
    world.fetch(&whole()).await;
    world.fake.edit(|data| data.expire("ghp_made-up-by-alex"));

    after(65).await;
    let fetched = world.cloud.fetch(&next()).await;

    assert!(
        matches!(fetched, Err(PortError::Login { .. })),
        "{fetched:?}"
    );
}

#[tokio::test(start_paused = true)]
async fn a_repo_that_left_the_settings_is_read_no_more() {
    let world = World::new(&SHOP[..2], &[7]).await;
    world.breaks("shop/web", Reply::says(500, "Oops"));
    world.fetch(&whole()).await;

    world.cloud.watch(vec!["shop/pay".into()], Vec::new());
    let fetched = world.fetch(&next()).await;

    assert_eq!(ids(&fetched), ["shop/pay#7"]);
    assert_eq!(fetched.data.expect("data").repos.len(), 1);
    assert_eq!(fetched.problems, [""; 0]);
}

#[tokio::test(start_paused = true)]
async fn without_repos_there_is_nothing_to_read() {
    let world = World::new(&[], &[]).await;

    let fetched = world.fetch(&whole()).await;

    let data = fetched.data.expect("data");
    assert_eq!(data.me.map(|me| me.name).as_deref(), Some("alex"));
    assert_eq!((data.repos, data.prs), (vec![], vec![]));
    assert_eq!(world.asked("OpenPrs").len(), 0);
}

/// GitHub refuses a whole question if one field in it needs a scope that the token
/// lacks, also if nobody has asked a team.
#[tokio::test(start_paused = true)]
async fn a_token_that_may_not_read_teams_reads_the_rest() {
    let world = World::without_teams(&SHOP[..2], &[7]).await;
    let ask = GitHubAsk {
        changed: vec![id("shop/pay", 7)],
        ..whole()
    };

    let fetched = world.fetch(&ask).await;

    assert_eq!(ids(&fetched), ["shop/pay#7", "shop/web#7"]);
    assert_eq!(fetched.problems, [""; 0]);
    assert_eq!(world.asked("OnePr").len(), 1);
}

const NODE_4: &str = "repository.pullRequests.nodes.3.mergeStateStatus";

/// A field that must not be `null` takes its whole pull request with it.
#[tokio::test(start_paused = true)]
async fn one_that_github_leaves_out_hides_no_others() {
    let world = World::new(&SHOP[..1], &(1..=30).collect::<Vec<_>>()).await;
    world.edit(|shop| shop.left_out = Some(4));

    let fetched = world.fetch(&whole()).await;

    assert_eq!(ids(&fetched).len(), 29);
    assert_eq!(world.asked("OpenPrs").len(), 3);
    assert_eq!(fetched.cut, [prs_of("shop/pay")]);
    let problem = "shop/pay: GitHub left out some of the open pull requests. \
                   GitHub doesn't let your login do this: Something is FORBIDDEN";
    assert_eq!(fetched.problems, [problem]);
}

#[tokio::test(start_paused = true)]
async fn more_than_100_and_one_left_out_are_two_problems() {
    let world = World::new(&SHOP[..1], &(1..=120).collect::<Vec<_>>()).await;
    world.edit(|shop| shop.left_out = Some(4));

    let fetched = world.fetch(&whole()).await;

    assert_eq!(world.asked("OpenPrs").len(), 10);
    let problems = fetched.problems.join(" ");
    assert!(problems.contains("more than 100"), "{problems}");
    assert!(problems.contains("GitHub left out some"), "{problems}");
}

/// Such as those of an organization that the login has no leave for.
#[tokio::test(start_paused = true)]
async fn a_list_that_github_shortens_is_cut() {
    let world = World::new(&SHOP[..1], &[7]).await;
    let list = world.edit(|shop| shop.list(&json!({"owner": "shop", "name": "pay", "first": 10})));
    let sso = "partial-results; organizations=21955855";
    world.breaks("shop/pay", list.header("X-GitHub-SSO", sso));

    let fetched = world.fetch(&whole()).await;

    assert_eq!(ids(&fetched), ["shop/pay#7"]);
    assert_eq!(fetched.cut, [prs_of("shop/pay")]);
    let problem = "shop/pay: GitHub left out some of the open pull requests. \
                   Open the repo on GitHub to see all of them.";
    assert_eq!(fetched.problems, [problem]);
}

/// It would never end, or its other pull requests would count as closed.
#[tokio::test(start_paused = true)]
async fn a_list_whose_next_page_is_unknown_is_cut() {
    for (nodes, pages) in [(vec![], 1), (vec![node(7)], 2)] {
        let world = World::new(&SHOP[..1], &[7]).await;
        world.gives("shop/pay", &nodes, Some("the same"));

        let fetched = world.fetch(&whole()).await;

        assert_eq!(world.asked("OpenPrs").len(), pages);
        assert_eq!(fetched.cut, [prs_of("shop/pay")]);
        let problem = "shop/pay: GitHub left out some of the open pull requests. \
                       Open the repo on GitHub to see all of them.";
        assert_eq!(fetched.problems, [problem]);
    }
}

/// The engine would take those that are missing for closed ones.
#[tokio::test(start_paused = true)]
async fn a_list_whose_second_page_fails_counts_as_not_read() {
    let world = World::new(&SHOP[..1], &(1..=30).collect::<Vec<_>>()).await;
    world.edit(|shop| shop.last_page = Some(1));

    let fetched = world.fetch(&whole()).await;

    assert_eq!(world.asked("OpenPrs").len(), 2);
    assert!(fetched.missing.contains(&prs_of("shop/pay")));
    assert_eq!(ids(&fetched), [""; 0]);
}

#[tokio::test(start_paused = true)]
async fn one_that_github_does_not_give_for_another_reason_is_not_gone() {
    let world = World::new(&SHOP[..1], &[7]).await;
    world.fetch(&whole()).await;
    let data = json!({"repository": {
        "viewerPermission": "WRITE",
        "defaultBranchRef": {"name": "main"},
        "pullRequest": null,
    }});
    let ask = GitHubAsk {
        changed: vec![id("shop/pay", 7)],
        ..next()
    };
    for errors in [
        &[("FORBIDDEN", "repository.pullRequest.mergeStateStatus")][..],
        &[],
    ] {
        let reply = Reply::graph(&data, errors);
        world.fake.edit(|data| {
            let old = std::mem::take(data).person("ghp_made-up-by-alex", 101, "alex");
            *data = old.answers("OnePr", move |_| reply.clone());
        });

        let fetched = world.fetch(&ask).await;

        assert_eq!((ids(&fetched), fetched.gone), (vec![], vec![]));
        assert_eq!(fetched.problems.len(), 1, "{:?}", fetched.problems);
    }
}

/// GitHub may have changed it between the two answers.
#[tokio::test(start_paused = true)]
async fn the_list_is_newer_than_what_was_read_by_name() {
    let world = World::new(&SHOP[..1], &[7]).await;
    let mut old = node(7);
    old["title"] = json!("Old");
    let one = Reply::graph(
        &json!({"repository": {
            "viewerPermission": "WRITE",
            "defaultBranchRef": {"name": "main"},
            "pullRequest": old,
        }}),
        &[],
    );
    world.gives("shop/pay", &[node(7)], None);
    let ask = GitHubAsk {
        changed: vec![id("shop/pay", 7)],
        ..whole()
    };
    world.edit(|shop| shop.one = Some(one));

    let prs = world.fetch(&ask).await.data.expect("data").prs;

    let titles: Vec<_> = prs.iter().map(|pr| pr.title.as_str()).collect();
    assert_eq!(titles, ["Retry failed webhooks"]);
}

#[tokio::test(start_paused = true)]
async fn one_of_a_repo_that_left_the_settings_is_not_asked_for() {
    let world = World::new(&SHOP[..1], &[7]).await;
    let ask = GitHubAsk {
        changed: vec![id("shop/web", 7)],
        ..whole()
    };

    let fetched = world.fetch(&ask).await;

    assert_eq!(world.asked("OnePr"), [""; 0]);
    assert_eq!(fetched.problems, [""; 0]);
}

/// How many lists were read about a minute after the first round, when this came
/// after that inbox.
async fn lists_after(inbox: Value, new: Value) -> usize {
    let numbers: Vec<u32> = (1..=95).collect();
    let world = World::with(&SHOP[..3], &numbers, true).await;
    world.fake.edit(|data| data.put("/notifications", inbox));
    world.fetch(&whole()).await;
    world.fake.edit(|data| data.put("/notifications", new));
    after(65).await;
    world.fetch(&next()).await;
    // Each of them has ten pages.
    world.asked("OpenPrs").len() / 10 - 3
}

#[tokio::test(start_paused = true)]
async fn the_first_notification_of_an_empty_inbox_counts() {
    assert_eq!(
        lists_after(json!([]), json!([news("shop/pay", 5)])).await,
        1
    );
}

#[tokio::test(start_paused = true)]
async fn only_news_about_pull_requests_and_checks_count() {
    for (kind, lists) in [("CheckSuite", 1), ("PullRequest", 1), ("Issue", 0)] {
        let mut new = news("shop/pay", 5);
        new["subject"]["type"] = json!(kind);
        let old = json!([news("shop/web", 1)]);
        assert_eq!(lists_after(old, json!([new])).await, lists, "{kind}");
    }
}

#[tokio::test(start_paused = true)]
async fn nobody_asks_for_news_with_the_last_requests() {
    let world = World::with(&SHOP[..1], &[7], true).await;
    let news = Reply::json(200, &json!([])).left("core", 100, 3_000);
    world.fake.on("GET", API, "/notifications", news);
    world.fetch(&whole()).await;

    after(130).await;
    world.fetch(&next()).await;

    let seen = world.fake.seen();
    let asked = seen.iter().filter(|x| x.url.path() == "/notifications");
    assert_eq!(asked.count(), 1);
}
