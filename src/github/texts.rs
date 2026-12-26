//! The title and the description of a pull request as somebody can read them now.

use serde::Deserialize;
use serde_json::json;

use super::error::Failed;
use super::reader::Reader;
use super::workflows::{owner_and_name, whole};
use crate::clean::{clean, clean_draft};
use crate::domain::PrId;
use crate::ports::PrTexts;

const PR_TEXTS: &str = "query PrTexts($owner: String!, $name: String!, $number: Int!) {
  repository(owner: $owner, name: $name) {
    pullRequest(number: $number) { title body }
  }
}";

#[derive(Deserialize)]
struct Answer {
    repository: Repo,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct Repo {
    pull_request: Option<Texts>,
}

#[derive(Deserialize)]
struct Texts {
    title: String,
    body: String,
}

pub(super) async fn read(on: &Reader, pr: &PrId) -> Result<PrTexts, Failed> {
    let (owner, name) = owner_and_name(&pr.repo)?;
    let variables = json!({"owner": owner, "name": name, "number": pr.number});
    let answer = whole(on.ask::<Answer>(PR_TEXTS, variables).await?)?;
    let Texts { title, body } = answer.repository.pull_request.ok_or(Failed::NotFound)?;
    Ok(PrTexts {
        title: clean(&title),
        body: clean_draft(&body),
    })
}

#[cfg(test)]
mod tests {
    use serde_json::Value;

    use super::*;
    use crate::github::fake::Reply;
    use crate::github::repos::tests::World;
    use crate::ports::{GitHub, PortError};

    const PAY: &str = "shop/pay";

    async fn texts(reply: Reply) -> Result<PrTexts, PortError> {
        let world = World::new(&[PAY], &[7]).await;
        world.fake.edit(|github| {
            *github = std::mem::take(github).query("PrTexts", reply);
        });
        let id = PrId {
            repo: PAY.into(),
            number: 7,
        };
        world.cloud.pr_texts(&id).await
    }

    fn with(pr: &Value) -> Value {
        json!({ "repository": { "pullRequest": pr } })
    }

    #[tokio::test(start_paused = true)]
    async fn the_texts_are_those_of_now_and_can_not_control_a_terminal() {
        let pr =
            json!({ "title": "Pay by\u{1b}[2J card", "body": "A form\r\n\r\nfor\u{202e} Visa" });
        let texts = texts(Reply::graph(&with(&pr), &[])).await;
        let expected = PrTexts {
            title: clean("Pay by\u{1b}[2J card"),
            body: "A form\n\nfor Visa".into(),
        };
        assert_eq!(texts, Ok(expected.clone()));
        assert!(!expected.title.contains('\u{1b}'));
    }

    /// An empty text would look like a pull request that says nothing.
    #[tokio::test(start_paused = true)]
    async fn without_the_pull_request_there_are_no_texts() {
        assert!(texts(Reply::graph(&with(&Value::Null), &[])).await.is_err());
        let half = json!({ "title": "Pay by card", "body": null });
        assert!(texts(Reply::graph(&with(&half), &[])).await.is_err());
    }
}
