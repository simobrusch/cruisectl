//! A deed on GitHub happens once, for the user who wanted it, or not at all.

mod again;
mod ends;
mod follow;
mod guards;
mod known;
mod notes;
mod orders;
mod plans;
mod settled;
mod stops;
mod talk;
mod texts;

use super::fake_hands::Hands;
use super::noted::{BREAK, REPAIR, rows, run_sql};
use super::*;
use crate::domain::{
    Consent, Deed, Errand, ItemRef, LogEntry, Made, MergeMethod, Pr, PrId, PrState, Repo,
    RepoRight, RerunWhat, Run, Sha, Stage,
};
use crate::ports::{Found, GitHubAsk, GitHubData, GitHubFetched, GitHubItem, LoginProblem, Ports};
use jiff::{SignedDuration, Timestamp};

const YES: Consent = Consent::Yes;

struct World {
    t: Setup,
    hands: Arc<Hands>,
}

impl World {
    async fn new() -> Self {
        let t = new_engine();
        let hands = Hands::new(database(&t.dir));
        let world = Self { t, hands };
        let engine = world.next_engine();
        engine.sync().await;
        engine.saved().await;
        let t = Setup { engine, ..world.t };
        Self { t, ..world }
    }

    /// Another engine with the same data, such as after a crash of the first.
    fn next_engine(&self) -> Engine {
        let ports = Ports {
            hands: self.hands.clone(),
            ..self.t.fake.ports()
        };
        Engine::with_pause(ports, open_store(&self.t.dir), true, Duration::ZERO)
    }

    fn login(&self) -> String {
        self.t.now().github_me.clone().expect("a login").id
    }

    /// The first open pull request of the demo.
    fn pr(&self) -> Pr {
        let now = self.t.now();
        let pr = now.prs.iter().find(|pr| pr.is_open());
        pr.expect("one in the demo").clone()
    }

    fn run(&self) -> Run {
        self.t.now().runs[0].clone()
    }

    async fn say(&self, request: u64, deed: &Deed, consent: &Consent) -> ActionOutcome {
        self.order(request, &deed.clone().into(), consent).await
    }

    async fn order(&self, request: u64, errand: &Errand, consent: &Consent) -> ActionOutcome {
        let me = self.login();
        let engine = &self.t.engine;
        let doing = engine.do_deed(self.t.me, request, Some(&me), errand.clone(), consent);
        doing.await
    }

    /// Asks about all of it at once, and says yes.
    async fn agree_to(&self, request: u64, errand: &Errand) -> ActionOutcome {
        let asked = self.order(request, errand, &Consent::None).await;
        assert!(matches!(asked, NeedsConfirmation(_)), "{asked:?}");
        self.order(request, errand, &YES).await
    }

    /// The engine crashes, and another one goes on with the same data.
    async fn after_a_crash(self) -> Self {
        let engine = self.next_engine();
        engine.sync().await;
        engine.saved().await;
        let t = Setup { engine, ..self.t };
        Self { t, ..self }
    }

    /// As if the user had waited for so long. With less than nothing, as if our clock
    /// was set back.
    fn wait_minutes(&self, minutes: i64) {
        let at = Timestamp::now() - SignedDuration::from_mins(minutes);
        let sql = format!(
            "UPDATE deeds SET json = json_set(json, '$.sent_at', '{at}', '$.first_sent_at', '{at}', \
             '$.state_at', '{at}')"
        );
        run_sql(&self.t, &sql);
    }

    /// Asks, and says yes to the question.
    async fn agree(&self, request: u64, deed: &Deed) -> ActionOutcome {
        self.ask(request, deed).await;
        self.say(request, deed, &YES).await
    }

    async fn ask(&self, request: u64, deed: &Deed) -> String {
        match self.say(request, deed, &Consent::None).await {
            NeedsConfirmation(question) => question,
            other => panic!("{other:?}"),
        }
    }

    /// The same without waiting for the end.
    async fn begin(&self, request: u64, deed: &Deed) -> JoinHandle<ActionOutcome> {
        self.ask(request, deed).await;
        let (engine, client, me) = (self.t.engine.clone(), self.t.me, self.login());
        let errand = deed.clone().into();
        let doing = async move {
            engine
                .do_deed(client, request, Some(&me), errand, &YES)
                .await
        };
        let task = tokio::spawn(doing);
        wait_ms(1).await;
        task
    }

    fn last_line(&self) -> LogEntry {
        self.t.now().log[0].clone()
    }

    /// From now on, GitHub has something else.
    async fn tell(&self, change: impl Fn(&mut GitHubData)) {
        let github = &self.t.fake.world.github;
        let fetched = github.fetch(&GitHubAsk::default()).await.expect("GitHub");
        let mut data = fetched.data.expect("data");
        let before: Vec<PrId> = data.prs.iter().map(|pr| pr.id.clone()).collect();
        change(&mut data);
        let is_there = |id: &PrId| data.prs.iter().any(|pr| pr.id == *id);
        let gone = before.into_iter().filter(|id| !is_there(id));
        let gone = gone.map(GitHubItem::Pr).collect();
        self.t.fake.tell_github(GitHubFetched {
            data: Some(data),
            gone,
            ..fetched
        });
    }
}

fn comment(pr: &PrId) -> Deed {
    let body = "Looks good to me.".into();
    let pr = pr.clone();
    Deed::Comment { pr, body }
}

fn merge(pr: &Pr) -> Deed {
    Deed::Merge {
        pr: pr.id.clone(),
        head: pr.head.clone(),
        base: pr.base.clone(),
        method: Some(MergeMethod::Squash),
        title: "Add card form".into(),
        body: String::new(),
    }
}

fn deploy(run: &Run) -> Deed {
    Deed::Deploy {
        repo: run.repo.clone(),
        run: run.id,
        attempt: run.attempt,
        head: run.head.clone(),
        environments: vec![(5, "production".into())],
        approve: true,
        comment: String::new(),
    }
}

/// GitHub did all of it.
fn made(text: &str) -> ActionOutcome {
    ActionOutcome::Made {
        text: text.into(),
        item: None,
        is_whole: true,
    }
}

fn lost() -> PortError {
    PortError::NoAnswer("GitHub's answer got lost.".into())
}

fn text(outcome: ActionOutcome) -> String {
    match outcome {
        Failed(text) => text,
        other => panic!("{other:?}"),
    }
}

#[tokio::test(start_paused = true)]
async fn sent_is_on_disk_before_the_call() {
    let w = World::new().await;
    let pr = w.pr();

    let outcome = w.agree(1, &comment(&pr.id)).await;

    assert_eq!(outcome, made(&format!("Commented on {}.", pr.id)));
    let sent = w.hands.sent.lock().expect("lock").clone();
    assert_eq!(sent.len(), 1);
    assert_eq!(sent[0].0, w.login());
    let seen = w.hands.logs.lock().expect("lock")[0].clone();
    assert_eq!(seen.len(), 1, "{seen:?}");
    assert_eq!(
        (seen[0].stage, seen[0].what.as_str()),
        (Stage::Sent, "GitHub: comment")
    );
    assert_eq!(seen[0].target, Some(pr.id.to_string()));
    w.t.engine.saved().await;
    let last = rows(&w.t).pop().expect("a row");
    assert_eq!((last.stage, last.result.as_str()), (Stage::Finished, "ok"));
    assert_eq!(last.id, seen[0].id);
    let all = format!("{:?}", rows(&w.t));
    assert!(
        !all.contains("Looks good"),
        "a text of the user is in the log"
    );
}

#[tokio::test(start_paused = true)]
async fn without_a_log_entry_nothing_is_sent() {
    let w = World::new().await;
    let deed = comment(&w.pr().id);
    run_sql(&w.t, BREAK);

    let text = text(w.agree(1, &deed).await);

    assert!(
        text.starts_with("Nothing was changed. The action log couldn't be saved"),
        "{text}"
    );
    assert!(w.hands.deeds().is_empty());
    run_sql(&w.t, REPAIR);
    assert!(matches!(
        w.agree(2, &deed).await,
        ActionOutcome::Made { .. }
    ));
}

#[tokio::test(start_paused = true)]
async fn nothing_goes_out_before_the_yes_to_this_very_question() {
    let w = World::new().await;
    let (pr, deed) = (w.pr(), comment(&w.pr().id));

    // Nobody has asked yet, so nobody can have agreed.
    assert!(matches!(w.say(1, &deed, &YES).await, NeedsConfirmation(_)));
    // This is about something else.
    assert!(matches!(
        w.say(1, &merge(&pr), &YES).await,
        NeedsConfirmation(_)
    ));
    // The question of another request.
    assert!(matches!(w.say(2, &deed, &YES).await, NeedsConfirmation(_)));
    assert!(w.hands.deeds().is_empty());

    assert!(matches!(
        w.say(2, &deed, &YES).await,
        ActionOutcome::Made { .. }
    ));
    // One yes is good for one deed.
    assert!(matches!(w.say(2, &deed, &YES).await, NeedsConfirmation(_)));
    assert_eq!(w.hands.deeds(), [deed]);
}

#[tokio::test(start_paused = true)]
async fn a_wrong_word_sends_nothing() {
    let w = World::new().await;
    let deed = deploy(&w.run());
    let typed = |word: &str| Consent::Typed(word.into());

    let asked = w.say(1, &deed, &Consent::None).await;

    let ActionOutcome::NeedsTyped { word, .. } = &asked else {
        panic!("{asked:?}");
    };
    assert_eq!(word, "production");
    for wrong in [typed("staging"), typed(""), typed("Production"), YES] {
        assert_eq!(w.say(1, &deed, &wrong).await, asked, "{wrong:?}");
    }
    assert!(w.hands.deeds().is_empty());
    assert!(w.t.now().log.is_empty());

    assert!(matches!(
        w.say(1, &deed, &typed("production")).await,
        ActionOutcome::Made { .. }
    ));
    assert_eq!(w.hands.deeds(), [deed]);
}

#[tokio::test(start_paused = true)]
async fn a_new_head_stops_the_deed() {
    let w = World::new().await;
    let deed = merge(&w.pr());
    let id = w.pr().id;
    w.ask(1, &deed).await;
    let newer = |data: &mut GitHubData| {
        for pr in data.prs.iter_mut().filter(|pr| pr.id == id) {
            pr.head = Sha("f".repeat(40));
        }
    };
    w.tell(newer).await;
    w.t.engine.sync().await;

    let text = text(w.say(1, &deed, &YES).await);

    let start = format!("Nothing was changed. {id} has other commits now");
    assert!(text.starts_with(&start), "{text}");
    assert!(w.hands.deeds().is_empty());
    assert!(w.t.now().log.is_empty());
}

#[tokio::test(start_paused = true)]
async fn what_the_user_may_not_do_is_not_sent() {
    let w = World::new().await;
    let deed = merge(&w.pr());
    let only_read = |data: &mut GitHubData| {
        let read = |repo: &Repo| Repo {
            right: RepoRight::Read,
            ..repo.clone()
        };
        data.repos = data.repos.iter().map(read).collect();
    };
    w.tell(only_read).await;
    w.t.engine.sync().await;

    let text = text(w.say(1, &deed, &Consent::None).await);

    assert!(text.contains("It needs write access."), "{text}");
    // A comment needs no such right.
    assert!(matches!(
        w.agree(2, &comment(&w.pr().id)).await,
        ActionOutcome::Made { .. }
    ));
}

#[tokio::test(start_paused = true)]
async fn a_run_that_was_started_again_is_left_alone() {
    let w = World::new().await;
    let run = w.run();
    let deed = Deed::Rerun {
        repo: run.repo.clone(),
        run: run.id,
        attempt: run.attempt + 1,
        what: RerunWhat::All,
    };

    let text = text(w.say(1, &deed, &Consent::None).await);

    assert!(text.contains("was started again meanwhile"), "{text}");
}

#[tokio::test(start_paused = true)]
async fn another_login_sends_nothing() {
    let w = World::new().await;
    let (me, deed) = (w.login(), comment(&w.pr().id));
    w.ask(1, &deed).await;
    let become_other = |data: &mut GitHubData| {
        data.me.as_mut().expect("a login").id = "somebody-else".into();
    };
    w.tell(become_other).await;
    w.t.engine.login_changed(Service::Github);

    for part in ["doesn't know yet who is logged in", "as somebody else now"] {
        let errand = deed.clone().into();
        let say = w.t.engine.do_deed(w.t.me, 1, Some(&me), errand, &YES);
        let text = text(say.await);
        assert!(text.contains(part), "{text}");
        w.t.engine.sync().await;
    }
    assert!(w.hands.deeds().is_empty());
}

#[tokio::test(start_paused = true)]
async fn deeds_on_the_same_pr_go_one_after_another() {
    let w = World::new().await;
    w.hands.take_seconds(3);
    let pr = w.pr();
    let run = w.run();
    let cancel = Deed::Cancel {
        repo: run.repo.clone(),
        run: run.id,
        attempt: run.attempt,
        force: false,
    };
    let start = Instant::now();

    let first = w.begin(1, &comment(&pr.id)).await;
    let second = w.begin(2, &merge(&pr)).await;
    let other = w.begin(3, &cancel).await;

    assert_eq!(w.hands.deeds(), [comment(&pr.id), cancel]);
    let under_way = w.t.now().under_way.clone();
    assert_eq!(
        under_way,
        [ItemRef::Pr(pr.id.clone()), ItemRef::Run(run.id)]
    );
    for task in [first, second, other] {
        assert!(matches!(
            task.await.expect("no panic"),
            ActionOutcome::Made { .. }
        ));
    }
    let sent = w.hands.sent.lock().expect("lock").clone();
    assert_eq!(sent[2].1, merge(&pr));
    assert!(sent[2].2 - start >= Duration::from_secs(3));
    wait_ms(1).await;
    assert!(w.t.now().under_way.is_empty());
}

/// The first of two windows was faster.
#[tokio::test(start_paused = true)]
async fn what_is_merged_meanwhile_is_not_merged_again() {
    let w = World::new().await;
    w.hands.take_seconds(3);
    let pr = w.pr();
    let first = w.begin(1, &merge(&pr)).await;
    let Deed::Merge { pr: id, head, .. } = merge(&pr) else {
        panic!("a merge");
    };
    let other = Deed::Merge {
        pr: id,
        head,
        base: pr.base.clone(),
        method: Some(MergeMethod::Rebase),
        title: String::new(),
        body: String::new(),
    };
    let second = w.begin(2, &other).await;
    let id = pr.id.clone();
    let merged = |data: &mut GitHubData| {
        for pr in data.prs.iter_mut().filter(|pr| pr.id == id) {
            pr.state = PrState::Merged(Timestamp::now());
        }
    };
    w.tell(merged).await;

    assert!(matches!(
        first.await.expect("no panic"),
        ActionOutcome::Made { .. }
    ));
    let text = text(second.await.expect("no panic"));

    assert_eq!(
        text,
        format!("Nothing was changed. {id} is already merged.")
    );
    assert_eq!(w.hands.deeds().len(), 1);
    assert_eq!(w.t.now().log.len(), 1);
}

#[tokio::test(start_paused = true)]
async fn what_is_gone_from_the_list_is_not_merged() {
    let w = World::new().await;
    let pr = w.pr();
    let id = pr.id.clone();
    w.tell(|data| data.prs.retain(|pr| pr.id != id)).await;
    w.t.engine.sync().await;

    let text = text(w.say(1, &merge(&pr), &Consent::None).await);

    assert_eq!(
        text,
        format!(
            "Nothing was changed. {} isn't among the pull requests any more. Look at it on GitHub.",
            pr.id
        )
    );
}
